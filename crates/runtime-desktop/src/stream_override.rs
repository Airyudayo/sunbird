//! Overrides Go Live capture/encoder quality (`DesktopVideoQuality` and video
//! budget caps) inside `PhoenixMediaEngine` on Linux without touching Discord's
//! gateway signaling or `premium_type`.
//!
//! Opt-in via `SUNBIRD_STREAM_OVERRIDE`, for example:
//! - `SUNBIRD_STREAM_OVERRIDE=1920x1080@60`
//! - `SUNBIRD_STREAM_OVERRIDE=1920x1080@60:8000` (max bitrate in kbps)
//! - `SUNBIRD_STREAM_OVERRIDE=1080p60` / `1440p60` / `4k60`

use std::{
   env,
   ffi::c_void,
   panic::{
      self,
      AssertUnwindSafe,
   },
   sync::{
      OnceLock,
      RwLock,
   },
};

use phoenix_hook::image::Image;
use phoenix_sigs::desktop;

const ENV_VAR: &str = "SUNBIRD_STREAM_OVERRIDE";
const UNLOCK_ENV_VAR: &str = "SUNBIRD_UNLOCK_STREAM";

/// `mov al, 1; ret` on x86-64.
const RETURN_TRUE: &[u8] = &[0xB0, 0x01, 0xC3];

/// `DesktopVideoQuality` passed to `RustEngineConnection::set_video_quality`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DesktopVideoQuality {
   pub degradation:    u8,
   pub pad:            [u8; 3],
   pub width:          i32,
   pub height:         i32,
   pub framerate:      i32,
   pub min_bitrate:    u32,
   pub target_bitrate: u32,
   pub max_bitrate:    u32,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct StreamOverride {
   pub width:          u32,
   pub height:         u32,
   pub framerate:      u32,
   pub min_bitrate:    u32,
   pub target_bitrate: u32,
   pub max_bitrate:    u32,
}

impl StreamOverride {
   /// Parses `SUNBIRD_STREAM_OVERRIDE`. Returns `None` when disabled or invalid.
   #[must_use]
   pub fn parse(raw: &str) -> Option<Self> {
      let trimmed = raw.trim();
      if trimmed.is_empty()
         || trimmed.eq_ignore_ascii_case("0")
         || trimmed.eq_ignore_ascii_case("off")
         || trimmed.eq_ignore_ascii_case("false")
      {
         return None;
      }

      let (spec, bitrate_kbps) = match trimmed.split_once(':') {
         Some((head, tail)) => (head.trim(), Some(tail.trim().parse::<u32>().ok()?)),
         None => (trimmed, None),
      };

      let (width, height, framerate) = parse_spec(spec)?;
      if width < 320 || height < 240 || framerate == 0 || framerate > 240 {
         return None;
      }

      let max_bitrate = bitrate_kbps
         .filter(|&kbps| kbps >= 500)
         .map_or_else(
            || default_max_bitrate(width, height, framerate),
            |kbps| kbps.saturating_mul(1_000),
         );
      let target_bitrate = (max_bitrate / 4).saturating_mul(3);
      let min_bitrate = (max_bitrate / 4).max(500_000);

      Some(Self {
         width,
         height,
         framerate,
         min_bitrate,
         target_bitrate,
         max_bitrate,
      })
   }

   #[must_use]
   pub fn apply_quality(self, orig: DesktopVideoQuality) -> DesktopVideoQuality {
      DesktopVideoQuality {
         degradation:    orig.degradation,
         pad:            orig.pad,
         width:          i32::try_from(self.width).unwrap_or(orig.width),
         height:         i32::try_from(self.height).unwrap_or(orig.height),
         framerate:      i32::try_from(self.framerate).unwrap_or(orig.framerate),
         min_bitrate:    orig.min_bitrate.max(self.min_bitrate),
         target_bitrate: orig.target_bitrate.max(self.target_bitrate),
         max_bitrate:    orig.max_bitrate.max(self.max_bitrate),
      }
   }

   #[must_use]
   pub const fn apply_budget(
      self,
      pixel_count: u32,
      max_fps: u32,
      min_br: u32,
      max_br: u32,
      target_br: u32,
   ) -> (u32, u32, u32, u32, u32) {
      let want_pixels = self.width.saturating_mul(self.height);
      let out_pixels = if pixel_count > 0 && pixel_count < want_pixels {
         want_pixels
      } else {
         pixel_count
      };
      let out_fps = if max_fps > 0 && max_fps < self.framerate {
         self.framerate
      } else {
         max_fps
      };
      let out_min = if min_br > 0 && min_br < self.min_bitrate {
         self.min_bitrate
      } else {
         min_br
      };
      let out_max = if max_br > 0 && max_br < self.max_bitrate {
         self.max_bitrate
      } else {
         max_br
      };
      let out_target = if target_br > 0 && target_br < self.target_bitrate {
         self.target_bitrate
      } else {
         target_br
      };
      (out_pixels, out_fps, out_min, out_max, out_target)
   }
}

fn parse_spec(spec: &str) -> Option<(u32, u32, u32)> {
   let lower = spec.to_ascii_lowercase();
   match lower.as_str() {
      "1080p60" | "1080p" => return Some((1920, 1080, 60)),
      "1080p30" => return Some((1920, 1080, 30)),
      "1440p60" | "1440p" => return Some((2560, 1440, 60)),
      "1440p30" => return Some((2560, 1440, 30)),
      "4k60" | "2160p60" | "4k" => return Some((3840, 2160, 60)),
      "4k30" | "2160p30" => return Some((3840, 2160, 30)),
      _ => {},
   }
   let (dims, fps_str) = lower.split_once('@')?;
   let (w_str, h_str) = dims.split_once('x')?;
   let width = w_str.trim().parse::<u32>().ok()?;
   let height = h_str.trim().parse::<u32>().ok()?;
   let framerate = fps_str.trim().parse::<u32>().ok()?;
   Some((width, height, framerate))
}

const fn default_max_bitrate(width: u32, height: u32, framerate: u32) -> u32 {
   let pixels = width.saturating_mul(height);
   if pixels >= 3840 * 2160 {
      if framerate >= 60 {
         16_000_000
      } else {
         12_000_000
      }
   } else if pixels >= 2560 * 1440 {
      if framerate >= 60 {
         12_000_000
      } else {
         8_000_000
      }
   } else if framerate >= 60 {
      8_000_000
   } else {
      5_000_000
   }
}

type SetVideoQualityFn = unsafe extern "C" fn(*mut c_void, *const DesktopVideoQuality);
type SetVideoBudgetFn = unsafe extern "C" fn(*mut c_void, u32, u32, u32, u32, u32);

struct PresetUnlock {
   func: usize,
   orig: [u8; 3],
}

struct Installed {
   quality_fn: SetVideoQualityFn,
   budget_fn:  Option<SetVideoBudgetFn>,
}

static PRESET_UNLOCK: OnceLock<PresetUnlock> = OnceLock::new();
static INSTALLED: OnceLock<Installed> = OnceLock::new();
static ACTIVE_OVERRIDE: RwLock<Option<StreamOverride>> = RwLock::new(None);

pub fn install(image: &Image<'static>) {
   install_preset_unlock(image);
   install_engine_override(image);
}

/// Toggles the Go Live preset entitlement patch (`1080p`/`1440p`/`Source`/`60fps`)
/// at runtime. Returns `true` when the patch state was applied.
#[must_use]
pub fn set_preset_unlock(enabled: bool) -> bool {
   let Some(state) = PRESET_UNLOCK.get() else {
      return false;
   };
   let Ok(image) = phoenix_runtime::target() else {
      return false;
   };
   let bytes: &[u8] = if enabled { RETURN_TRUE } else { &state.orig };
   // SAFETY: `state.func` is a verified leaf `fn(...) -> bool` located by sigs.
   match unsafe { image.write_code(state.func, bytes) } {
      Ok(()) => {
         log::info!(
            "stream unlock: Go Live presets {} @ {:#x}",
            if enabled { "unlocked" } else { "restored" },
            state.func,
         );
         true
      },
      Err(err) => {
         log::warn!("stream unlock: failed to update {:#x}: {err}", state.func);
         false
      },
   }
}

/// Updates or clears the `PhoenixMediaEngine` stream quality override at runtime.
/// Returns `true` if the engine vtable hook is installed and the spec was accepted
/// (or cleared with `None`).
#[must_use]
pub fn set_engine_override(spec: Option<&str>) -> bool {
   if INSTALLED.get().is_none() {
      return false;
   }
   let parsed = match spec {
      None => None,
      Some(raw) => {
         let trimmed = raw.trim();
         if trimmed.is_empty()
            || trimmed.eq_ignore_ascii_case("off")
            || trimmed.eq_ignore_ascii_case("false")
            || trimmed == "0"
         {
            None
         } else {
            let Some(cfg) = StreamOverride::parse(trimmed) else {
               log::warn!("stream override: ignoring invalid spec {raw:?}");
               return false;
            };
            Some(cfg)
         }
      },
   };
   if let Ok(mut guard) = ACTIVE_OVERRIDE.write() {
      *guard = parsed;
   }
   match parsed {
      Some(cfg) => log::info!(
         "stream override: active ({}x{}@{}fps, max {} kbps)",
         cfg.width,
         cfg.height,
         cfg.framerate,
         cfg.max_bitrate / 1_000,
      ),
      None => log::info!("stream override: disabled"),
   }
   true
}

fn preset_unlock_enabled() -> bool {
   env::var(UNLOCK_ENV_VAR).map_or(true, |raw| {
      let trimmed = raw.trim();
      !(trimmed.eq_ignore_ascii_case("0")
         || trimmed.eq_ignore_ascii_case("off")
         || trimmed.eq_ignore_ascii_case("false"))
   })
}

fn install_preset_unlock(image: &Image<'static>) {
   let func = match desktop::stream_quality_check(image) {
      Ok(func) => func,
      Err(err) => {
         log::warn!("stream unlock: {err}, leaving Go Live presets gated");
         return;
      },
   };
   let Some(orig_slice) = image.read(func, RETURN_TRUE.len()) else {
      log::warn!("stream unlock: could not read original prologue @ {func:#x}");
      return;
   };
   let Ok(orig) = <[u8; 3]>::try_from(orig_slice) else {
      return;
   };
   let _ = PRESET_UNLOCK.set(PresetUnlock { func, orig });
   if preset_unlock_enabled() {
      // SAFETY: `func` is a verified leaf `fn(...) -> bool` located by sigs,
      // patched during `prepare` before Discord's threads run.
      match unsafe { image.write_code(func, RETURN_TRUE) } {
         Ok(()) => log::info!("stream unlock: Go Live presets unlocked @ {func:#x}"),
         Err(err) => log::warn!("stream unlock: failed to patch {func:#x}: {err}"),
      }
   }
}

fn install_engine_override(image: &Image<'static>) {
   if let Ok(raw) = env::var(ENV_VAR) {
      if let Some(cfg) = StreamOverride::parse(&raw) {
         if let Ok(mut guard) = ACTIVE_OVERRIDE.write() {
            *guard = Some(cfg);
         }
      } else if !raw.trim().is_empty() && !raw.eq_ignore_ascii_case("off") && raw.trim() != "0" {
         log::warn!("stream override: ignoring invalid {ENV_VAR}={raw:?}");
      }
   }

   let found = match desktop::stream_quality_vtable(image) {
      Ok(found) => found,
      Err(err) => {
         log::warn!("stream override: {err}, leaving Go Live quality untouched");
         return;
      },
   };

   // SAFETY: `quality_fn` and `budget_fn` are verified vtable targets in
   // `RustEngineConnection` matching these SysV x86-64 signatures.
   let quality_fn = unsafe { std::mem::transmute::<usize, SetVideoQualityFn>(found.quality_fn) };
   let budget_fn = found
      .budget_fn
      .map(|addr| unsafe { std::mem::transmute::<usize, SetVideoBudgetFn>(addr) });

   let _ = INSTALLED.set(Installed {
      quality_fn,
      budget_fn,
   });

   let mut writes = vec![(found.quality_slot, set_video_quality_detour as *const () as usize)];
   if let Some(slot) = found.budget_slot
      && budget_fn.is_some()
   {
      writes.push((slot, set_video_budget_detour as *const () as usize));
   }

   // SAFETY: each slot is a verified `.data.rel.ro` vtable slot in
   // `RustEngineConnection`, swapped during `prepare` before threads run.
   match unsafe { image.swap_words(&writes) } {
      Ok(_) => {
         if let Ok(guard) = ACTIVE_OVERRIDE.read()
            && let Some(cfg) = *guard
         {
            log::info!(
               "stream override: active ({}x{}@{}fps, max {} kbps, {} vtable slot(s))",
               cfg.width,
               cfg.height,
               cfg.framerate,
               cfg.max_bitrate / 1_000,
               writes.len(),
            );
         } else {
            log::debug!("stream override: hooked {} vtable slot(s) (standby)", writes.len());
         }
      },
      Err(err) => log::error!("stream override: failed to swap vtable slots: {err}"),
   }
}

unsafe extern "C" fn set_video_quality_detour(
   this: *mut c_void,
   quality: *const DesktopVideoQuality,
) {
   let Some(installed) = INSTALLED.get() else {
      return;
   };
   let active = ACTIVE_OVERRIDE.read().ok().and_then(|g| *g);
   let mut overridden = None;
   if let Some(cfg) = active
      && !quality.is_null()
   {
      let _ = panic::catch_unwind(AssertUnwindSafe(|| {
         // SAFETY: `quality` is a valid `&DesktopVideoQuality` passed by libdiscord.
         let orig = unsafe { *quality };
         if orig.width > 0 && orig.height > 0 {
            let next = cfg.apply_quality(orig);
            log::info!(
               "stream override: DesktopVideoQuality {}x{}@{}fps ({}..{} bps) -> {}x{}@{}fps ({}..{} bps)",
               orig.width,
               orig.height,
               orig.framerate,
               orig.target_bitrate,
               orig.max_bitrate,
               next.width,
               next.height,
               next.framerate,
               next.target_bitrate,
               next.max_bitrate,
            );
            overridden = Some(next);
         }
      }));
   }
   let ptr = overridden.as_ref().map_or(quality, std::ptr::from_ref);
   // SAFETY: forwards to original `RustEngineConnection::set_video_quality`.
   unsafe { (installed.quality_fn)(this, ptr) };
}

unsafe extern "C" fn set_video_budget_detour(
   this: *mut c_void,
   pixel_count: u32,
   max_fps: u32,
   min_br: u32,
   max_br: u32,
   target_br: u32,
) {
   let Some(installed) = INSTALLED.get() else {
      return;
   };
   let Some(orig) = installed.budget_fn else {
      return;
   };
   let active = ACTIVE_OVERRIDE.read().ok().and_then(|g| *g);
   let (p, f, mn, mx, tg) = active.map_or((pixel_count, max_fps, min_br, max_br, target_br), |cfg| {
      cfg.apply_budget(pixel_count, max_fps, min_br, max_br, target_br)
   });
   if (p, f, mn, mx, tg) != (pixel_count, max_fps, min_br, max_br, target_br) {
      log::info!(
         "stream override: video budget pixels {pixel_count}->{p}, fps {max_fps}->{f}, max_br {max_br}->{mx}"
      );
   }
   // SAFETY: forwards to original 5-u32 video budget setter.
   unsafe { orig(this, p, f, mn, mx, tg) };
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn parses_explicit_and_shorthand_specs() {
      let full = StreamOverride::parse("1920x1080@60").unwrap();
      assert_eq!((full.width, full.height, full.framerate), (1920, 1080, 60));
      assert_eq!(full.max_bitrate, 8_000_000);
      assert_eq!(full.target_bitrate, 6_000_000);

      let custom_br = StreamOverride::parse("2560x1440@60:10000").unwrap();
      assert_eq!(
         (custom_br.width, custom_br.height, custom_br.framerate),
         (2560, 1440, 60)
      );
      assert_eq!(custom_br.max_bitrate, 10_000_000);
      assert_eq!(custom_br.target_bitrate, 7_500_000);
      assert_eq!(custom_br.min_bitrate, 2_500_000);

      assert_eq!(StreamOverride::parse("1080p60"), Some(full));
      assert!(StreamOverride::parse("4k60").is_some());
   }

   #[test]
   fn rejects_disabled_and_invalid_specs() {
      for bad in ["", "0", "off", "FALSE", "100x100@60", "1920x1080@0", "1920x1080@60:abc", "nope"] {
         assert_eq!(StreamOverride::parse(bad), None, "expected None for {bad:?}");
      }
   }

   #[test]
   fn applies_quality_and_budget_overrides() {
      let cfg = StreamOverride::parse("1920x1080@60:8000").unwrap();
      let orig = DesktopVideoQuality {
         degradation:    2,
         pad:            [0; 3],
         width:          1280,
         height:         720,
         framerate:      30,
         min_bitrate:    500_000,
         target_bitrate: 2_500_000,
         max_bitrate:    4_000_000,
      };
      let next = cfg.apply_quality(orig);
      assert_eq!(next.degradation, 2);
      assert_eq!((next.width, next.height, next.framerate), (1920, 1080, 60));
      assert_eq!(next.max_bitrate, 8_000_000);

      let (pixels, fps, mn, mx, tg) =
         cfg.apply_budget(1280 * 720, 30, 500_000, 4_000_000, 2_500_000);
      assert_eq!(pixels, 1920 * 1080);
      assert_eq!(fps, 60);
      assert_eq!((mn, tg, mx), (2_000_000, 6_000_000, 8_000_000));
   }
}
