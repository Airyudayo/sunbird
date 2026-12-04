//! Linux engine quality and budget vtable setters.

use phoenix_hook::{
   image::{Format, Image},
   x86::Abi,
};

use crate::{
   Found,
   index::{Index, Isa},
   one,
};

/// Vtable slots in `libdiscord_engine_adapter::rust_engine`'s connection vtable
/// that push `DesktopVideoQuality` and video budget caps into `PhoenixMediaEngine`.
#[derive(Clone, Copy, Debug)]
pub struct StreamQualityVtable {
   pub quality_slot: usize,
   pub quality_fn:   usize,
   pub budget_slot:  Option<usize>,
   pub budget_fn:    Option<usize>,
}

/// Finds `set_video_quality(&self, &DesktopVideoQuality)` and its sibling
/// 5-u32 video budget setter in the `RustEngineConnection` vtable on Linux.
///
/// Both slots sit in the same vtable as `set_screen_capture_settings` (anchored
/// by `"go live capture settings unchanged: nothing to apply"`) and call the
/// same `PhoenixMediaEngine::apply_video_config` entrypoint.
pub fn stream_quality_vtable(ix: &Index<'_>) -> Found<StreamQualityVtable> {
   let image = ix.image;
   if image.format != Format::Elf
      || !matches!(ix.isa, Isa::X86_64 { win64: false })
      || Abi::of(image) != Abi::SysV
   {
      return Err("stream quality vtable is decoded on Linux builds only".to_owned());
   }
   let capture_fn = ix
      .literal(b"go live capture settings unchanged: nothing to apply")
      .one("set_screen_capture_settings")?
      .start;

   let code_at = |slot: usize| image.read_usize(slot).filter(|&func| image.is_code(func));
   // Skips the `.rela.dyn` addend `sigscan` also sees.
   let capture_slot = one(
      "RustEngineConnection vtable slot",
      &image
         .pointers_to(capture_fn)
         .into_iter()
         .filter(|&slot| slot >= 8 && code_at(slot - 8).is_some() && code_at(slot + 8).is_some())
         .collect::<Vec<_>>(),
   )?;

   let mut quality_hits = Vec::new();
   for offset in -24_isize..=48_isize {
      let Some(slot) = capture_slot.checked_add_signed(offset * 8) else {
         continue;
      };
      let Some(func) = code_at(slot) else {
         continue;
      };
      let Some((lines, apply_fn)) = single_call_target(image, func) else {
         continue;
      };
      let has_dims = lines
         .iter()
         .any(|l| l.text.contains("movq ") && l.text.contains("[rsi+4]"));
      let has_fps = lines.iter().any(|l| l.text.contains("[rsi+0Ch]"));
      let has_bitrates = lines.iter().any(|l| l.text.contains("[rsi+10h]"))
         && lines.iter().any(|l| l.text.contains("[rsi+18h]"));
      if has_dims && has_fps && has_bitrates {
         quality_hits.push((slot, func, apply_fn));
      }
   }
   let (quality_slot, quality_fn, apply_fn) = one("set_video_quality vtable slot", &quality_hits)?;

   let mut budget_hits = Vec::new();
   for offset in -24_isize..=48_isize {
      let Some(slot) = capture_slot.checked_add_signed(offset * 8) else {
         continue;
      };
      if slot == quality_slot {
         continue;
      }
      let Some(func) = code_at(slot) else {
         continue;
      };
      let Some((lines, callee)) = single_call_target(image, func) else {
         continue;
      };
      if callee != apply_fn {
         continue;
      }
      let stores_5_args = ["esi", "edx", "ecx", "r8d", "r9d"]
         .into_iter()
         .all(|reg| lines.iter().any(|l| l.text.starts_with("mov [rsp+") && l.text.ends_with(reg)));
      if stores_5_args {
         budget_hits.push((slot, func));
      }
   }
   let (budget_slot, budget_fn) = if budget_hits.len() == 1 {
      (Some(budget_hits[0].0), Some(budget_hits[0].1))
   } else {
      (None, None)
   };

   Ok(StreamQualityVtable {
      quality_slot,
      quality_fn,
      budget_slot,
      budget_fn,
   })
}

fn single_call_target(image: &Image<'_>, func: usize) -> Option<(Vec<phoenix_hook::x86::Line>, usize)> {
   let (start, end) = image.function_bounds(func)?;
   let size = end - start;
   if !(100..=400).contains(&size) {
      return None;
   }
   let lines = phoenix_hook::x86::disasm(image.read(start, size)?, start, usize::MAX);
   let mut calls = lines
      .iter()
      .filter(|line| line.text.starts_with("call "))
      .filter_map(|line| {
         line.target.or_else(|| {
            // Indirect GOT/RIP-relative call: `call qword ptr [addr]`
            let hex = line.text.split('[').nth(1)?.split(']').next()?;
            let trimmed = hex.trim_end_matches(['h', 'H']);
            let ptr = usize::from_str_radix(trimmed, 16).ok()?;
            image.read_usize(ptr)
         })
      })
      .collect::<Vec<_>>();
   calls.sort_unstable();
   calls.dedup();
   if calls.len() != 1 {
      return None;
   }
   Some((lines, calls[0]))
}

/// Finds the `test reg, reg; je <cleanup>` guard in `probe_hardware_ladder`.
///
/// Turns `test` (`0x85`) into `xor` (`0x31`) so the probe jumps to its
/// original candidate-drop and `None` return path.
pub fn hardware_ladder_probe(ix: &Index<'_>) -> Found<crate::locate::CodePatch> {
   let image = ix.image;
   if image.format != Format::Elf
      || !matches!(ix.isa, Isa::X86_64 { win64: false })
      || Abi::of(image) != Abi::SysV
   {
      return Err("hardware ladder probe is decoded on Linux builds only".to_owned());
   }
   let func = ix
      .literal(b"hardware ladder probe: open failed")
      .one("hardware ladder probe")?;
   let (start, end) = (func.start, func.end);
   let code = image
      .read(start, (end - start).min(512))
      .ok_or_else(|| format!("unreadable hardware ladder probe @ {start:#x}"))?;
   let lines = phoenix_hook::x86::disasm(code, start, 80);
   let midpoint = start + (end - start) / 2;
   let mut sites = Vec::new();
   for pair in lines.windows(2) {
      let [test_line, je_line] = pair else {
         continue;
      };
      if !test_line.text.starts_with("test ") || !je_line.text.starts_with("je ") {
         continue;
      }
      let Some(target) = je_line.target else {
         continue;
      };
      if !(midpoint..end).contains(&target) {
         continue;
      }
      let Some(bytes) = image.read(test_line.addr, 3) else {
         continue;
      };
      if matches!(bytes[0], 0x48 | 0x49 | 0x4C | 0x4D) && bytes[1] == 0x85 {
         sites.push(test_line.addr + 1);
      }
   }
   let site = one("hardware ladder probe guard", &sites)?;
   Ok(crate::locate::CodePatch {
      site,
      len: 1,
      shipped: [0x85, 0, 0, 0],
      patched: [0x31, 0, 0, 0],
   })
}
