//! Prevents Discord Phoenix's Linux soundshare (`Error: 1001` / code 505)
//! timeout loop on `pipewire-pulse`.
//!
//! `soundshare::linux` enumerates every `PulseAudio` sink-input of a shared app
//! (including paused/corked browser tabs) and opens a monitor record stream for
//! each one. On `pipewire-pulse`, a monitor stream attached to a corked node
//! receives no clock ticks and fails after 30 s with `Timeout`, tripping AV
//! error 1001. Filtering out `corked != 0` entries in the GOT-hooked
//! `pa_context_get_sink_input_info{,_list}` callbacks lets Discord capture only
//! active streams and pick up newly unpaused ones via normal change events.

use std::{
   ffi::{
      CStr,
      c_char,
      c_void,
   },
   panic::{
      self,
      AssertUnwindSafe,
   },
   sync::{
      OnceLock,
      atomic::{
         AtomicBool,
         Ordering,
      },
   },
};

use phoenix_hook::image::Image;

/// `offsetof(pa_sink_input_info, index)` on x86-64 Linux (`libpulse 17`).
const SINK_INPUT_INDEX_OFFSET: usize = 0;
/// `offsetof(pa_sink_input_info, proplist)` on x86-64 Linux (`libpulse 17`).
const SINK_INPUT_PROPLIST_OFFSET: usize = 344;
/// `offsetof(pa_sink_input_info, corked)` on x86-64 Linux (`libpulse 17`).
const SINK_INPUT_CORKED_OFFSET: usize = 352;

type SinkInputInfoCb =
   unsafe extern "C" fn(ctx: *mut c_void, info: *const c_void, eol: i32, userdata: *mut c_void);

type GetSinkInputInfoListFn =
   unsafe extern "C" fn(ctx: *mut c_void, cb: SinkInputInfoCb, userdata: *mut c_void) -> *mut c_void;

type GetSinkInputInfoFn = unsafe extern "C" fn(
   ctx: *mut c_void,
   idx: u32,
   cb: SinkInputInfoCb,
   userdata: *mut c_void,
) -> *mut c_void;

type ProplistGetsFn = unsafe extern "C" fn(p: *const c_void, key: *const c_char) -> *const c_char;

struct WrappedCb {
   cb:       SinkInputInfoCb,
   userdata: *mut c_void,
}

struct Installed {
   get_list:      GetSinkInputInfoListFn,
   get_one:       GetSinkInputInfoFn,
   proplist_gets: Option<ProplistGetsFn>,
}

static INSTALLED: OnceLock<Installed> = OnceLock::new();
static ENABLED: AtomicBool = AtomicBool::new(true);

/// Enables or disables filtering of corked/idle `PulseAudio` sink inputs at runtime.
pub fn set_enabled(enabled: bool) -> bool {
   if INSTALLED.get().is_none() {
      return false;
   }
   ENABLED.store(enabled, Ordering::Relaxed);
   log::info!(
      "soundshare fix: {}",
      if enabled { "enabled" } else { "disabled" }
   );
   true
}

pub fn install(image: &Image<'static>) {
   // SAFETY: querying standard `libpulse.so.0` C symbols via `RTLD_DEFAULT`.
   let list_addr = unsafe { libc::dlsym(libc::RTLD_DEFAULT, c"pa_context_get_sink_input_info_list".as_ptr()) } as usize;
   // SAFETY: querying standard `libpulse.so.0` C symbols via `RTLD_DEFAULT`.
   let one_addr = unsafe { libc::dlsym(libc::RTLD_DEFAULT, c"pa_context_get_sink_input_info".as_ptr()) } as usize;
   // SAFETY: querying standard `libpulse.so.0` C symbols via `RTLD_DEFAULT`.
   let proplist_gets_addr =
      unsafe { libc::dlsym(libc::RTLD_DEFAULT, c"pa_proplist_gets".as_ptr()) } as usize;
   if list_addr == 0 || one_addr == 0 {
      log::debug!("soundshare fix: libpulse symbols not loaded, skipping");
      return;
   }

   let list_slots = image.pointers_to(list_addr);
   let one_slots = image.pointers_to(one_addr);
   if list_slots.is_empty() && one_slots.is_empty() {
      log::warn!("soundshare fix: no GOT slots for pa_context_get_sink_input_info*");
      return;
   }

   // SAFETY: `list_addr` and `one_addr` come from `dlsym` for libpulse's
   // `pa_context_get_sink_input_info_list` and `pa_context_get_sink_input_info`.
   let get_list = unsafe { std::mem::transmute::<usize, GetSinkInputInfoListFn>(list_addr) };
   // SAFETY: same as above.
   let get_one = unsafe { std::mem::transmute::<usize, GetSinkInputInfoFn>(one_addr) };
   let proplist_gets = (proplist_gets_addr != 0)
      // SAFETY: `proplist_gets_addr` comes from `dlsym` for `pa_proplist_gets`.
      .then(|| unsafe { std::mem::transmute::<usize, ProplistGetsFn>(proplist_gets_addr) });
   let _ = INSTALLED.set(Installed {
      get_list,
      get_one,
      proplist_gets,
   });

   let mut writes = Vec::with_capacity(list_slots.len() + one_slots.len());
   for slot in list_slots {
      writes.push((slot, get_sink_input_info_list_detour as *const () as usize));
   }
   for slot in one_slots {
      writes.push((slot, get_sink_input_info_detour as *const () as usize));
   }

   // SAFETY: GOT slots in the host image holding libpulse function pointers,
   // swapped during `prepare` before Discord's audio threads run.
   match unsafe { image.swap_words(&writes) } {
      Ok(_) => log::info!(
         "soundshare fix: hooked {} libpulse GOT slot(s) to skip corked sink inputs",
         writes.len(),
      ),
      Err(err) => log::warn!("soundshare fix: failed to swap GOT slots: {err}"),
   }
}

unsafe extern "C" fn get_sink_input_info_list_detour(
   ctx: *mut c_void,
   cb: SinkInputInfoCb,
   userdata: *mut c_void,
) -> *mut c_void {
   let Some(installed) = INSTALLED.get() else {
      return std::ptr::null_mut();
   };
   let wrapped = Box::into_raw(Box::new(WrappedCb { cb, userdata }));
   // SAFETY: forwards to libpulse with our wrapper callback; `wrapped` is freed
   // on the terminal `eol != 0` callback or immediately if libpulse returns null.
   let op = unsafe { (installed.get_list)(ctx, filter_corked_cb, wrapped.cast()) };
   if op.is_null() {
      // SAFETY: libpulse rejected the call so the callback will never fire.
      let _ = unsafe { Box::from_raw(wrapped) };
   }
   op
}

unsafe extern "C" fn get_sink_input_info_detour(
   ctx: *mut c_void,
   idx: u32,
   cb: SinkInputInfoCb,
   userdata: *mut c_void,
) -> *mut c_void {
   let Some(installed) = INSTALLED.get() else {
      return std::ptr::null_mut();
   };
   let wrapped = Box::into_raw(Box::new(WrappedCb { cb, userdata }));
   // SAFETY: forwards to libpulse with our wrapper callback; `wrapped` is freed
   // on the terminal `eol != 0` callback or immediately if libpulse returns null.
   let op = unsafe { (installed.get_one)(ctx, idx, filter_corked_cb, wrapped.cast()) };
   if op.is_null() {
      // SAFETY: libpulse rejected the call so the callback will never fire.
      let _ = unsafe { Box::from_raw(wrapped) };
   }
   op
}

unsafe extern "C" fn filter_corked_cb(
   ctx: *mut c_void,
   info: *const c_void,
   eol: i32,
   userdata: *mut c_void,
) {
   if userdata.is_null() {
      return;
   }
   if eol != 0 {
      // SAFETY: `eol != 0` is guaranteed by PulseAudio to be the final callback
      // for this operation, so we reclaim the boxed `WrappedCb`.
      let wrapped = unsafe { Box::from_raw(userdata.cast::<WrappedCb>()) };
      // SAFETY: forwards terminal `eol` notification to Discord's callback.
      unsafe { (wrapped.cb)(ctx, info, eol, wrapped.userdata) };
      return;
   }

   // SAFETY: `userdata` remains owned until the terminal `eol != 0` callback.
   let wrapped = unsafe { &*userdata.cast::<WrappedCb>() };
   let mut skip = false;
   if !info.is_null() && ENABLED.load(Ordering::Relaxed) {
      let _ = panic::catch_unwind(AssertUnwindSafe(|| {
         // SAFETY: `info` is a valid `pa_sink_input_info` pointer from libpulse.
         let corked = unsafe { info.byte_add(SINK_INPUT_CORKED_OFFSET).cast::<i32>().read() };
         if corked != 0 {
            // SAFETY: `index` is at offset 0 of `pa_sink_input_info`.
            let index = unsafe { info.byte_add(SINK_INPUT_INDEX_OFFSET).cast::<u32>().read() };
            log::debug!("soundshare fix: skipping corked sink input #{index}");
            skip = true;
            return;
         }
         // Skip idle-timeout / dummy TTS sinks (e.g. `speech-dispatcher-dummy`)
         // that stay uncorked while producing no audio and trigger 30s timeouts.
         if let Some(proplist_gets) = INSTALLED.get().and_then(|inst| inst.proplist_gets) {
            // SAFETY: `proplist` is a `*const pa_proplist` at offset 344.
            let proplist = unsafe {
               info
                  .byte_add(SINK_INPUT_PROPLIST_OFFSET)
                  .cast::<*const c_void>()
                  .read()
            };
            if !proplist.is_null() {
               // SAFETY: `proplist` is owned by `info` for the callback's duration.
               let app = unsafe { proplist_gets(proplist, c"application.name".as_ptr()) };
               let is_speech_dispatcher = !app.is_null()
                  // SAFETY: libpulse returns a NUL-terminated UTF-8/C string.
                  && unsafe { CStr::from_ptr(app) }
                     .to_bytes()
                     .starts_with(b"speech-dispatcher");
               // SAFETY: same as above.
               let has_idle_timeout =
                  !unsafe { proplist_gets(proplist, c"pulse.idle.timeout".as_ptr()) }.is_null();
               if is_speech_dispatcher || has_idle_timeout {
                  // SAFETY: `index` is at offset 0 of `pa_sink_input_info`.
                  let index = unsafe { info.byte_add(SINK_INPUT_INDEX_OFFSET).cast::<u32>().read() };
                  log::debug!("soundshare fix: skipping idle/dummy sink input #{index}");
                  skip = true;
               }
            }
         }
      }));
   }
   if !skip {
      // SAFETY: forwards active (`corked == 0`) sink input to Discord's callback.
      unsafe { (wrapped.cb)(ctx, info, 0, wrapped.userdata) };
   }
}
