//! Prevents Discord Phoenix's background hardware ladder probe from
//! repeatedly switching Go Live back from `libvpx/VP8` to `vulkan-vaapi` when
//! running with `LIBVA_DRIVER_NAME=i965` (whose `i965_drv_video.so` fails
//! `cros_codecs` stateless H.264 encode with `invalid parameter` and causes
//! Go Live to abort with `No video encoder available` after ~1-2 minutes).
//!
//! Enabled automatically when `LIBVA_DRIVER_NAME=i965` or when
//! `SUNBIRD_DISABLE_HW_LADDER=1`.

use std::env;

use phoenix_hook::image::Image;
use phoenix_sigs::desktop;

const ENV_VAR: &str = "SUNBIRD_DISABLE_HW_LADDER";

/// `SysV` x86-64 sret `None` (`[rdi] = 0xFF; [rdi + 8] = 0; rax = rdi; ret`).
const RETURN_NONE: &[u8] = &[
   0xC6, 0x07, 0xFF, // mov byte ptr [rdi], 0xff
   0x48, 0xC7, 0x47, 0x08, 0x00, 0x00, 0x00, 0x00, // mov qword ptr [rdi + 8], 0
   0x48, 0x89, 0xF8, // mov rax, rdi
   0xC3, // ret
];

fn should_enable() -> bool {
   if let Ok(raw) = env::var(ENV_VAR) {
      let trimmed = raw.trim();
      if trimmed == "1"
         || trimmed.eq_ignore_ascii_case("true")
         || trimmed.eq_ignore_ascii_case("on")
      {
         return true;
      }
      if trimmed == "0"
         || trimmed.eq_ignore_ascii_case("false")
         || trimmed.eq_ignore_ascii_case("off")
      {
         return false;
      }
   }
   env::var("LIBVA_DRIVER_NAME").is_ok_and(|v| v.trim().eq_ignore_ascii_case("i965"))
}

/// Installs the `hardware_ladder_probe` patch when `LIBVA_DRIVER_NAME=i965` or
/// `SUNBIRD_DISABLE_HW_LADDER=1`.
pub fn install(image: &Image<'static>) {
   if !should_enable() {
      return;
   }
   let func = match desktop::hardware_ladder_probe(image) {
      Ok(func) => func,
      Err(err) => {
         log::warn!("vaapi_fix: {err}");
         return;
      },
   };
   // SAFETY: `func` is `probe_hardware_ladder(out: *mut ProbeResult, ...)`
   // located by `sigs::desktop::hardware_ladder_probe`; patched during startup
   // before Discord's media threads spawn.
   match unsafe { image.write_code(func, RETURN_NONE) } {
      Ok(()) => log::info!("vaapi_fix: disabled background hardware ladder probe @ {func:#x}"),
      Err(err) => log::warn!("vaapi_fix: failed to patch {func:#x}: {err}"),
   }
}

