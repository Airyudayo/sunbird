const applyUnlock = (on: boolean) => {
   if (phoenix.ui.setStreamUnlock) {
      phoenix.ui.setStreamUnlock(on);
   }
};

const applyAudioFix = (on: boolean) => {
   if (phoenix.ui.setSoundshareFix) {
      phoenix.ui.setSoundshareFix(on);
   }
};

const applyOverride = (enabled: boolean, spec: string) => {
   if (phoenix.ui.setStreamOverride) {
      phoenix.ui.setStreamOverride(enabled ? spec : null);
   }
};

const settings = phoenix.settings.define({
   unlockPresets: {
      type: "switch",
      title: "Unlock Go Live presets (1080p / 1440p / Source / 60 FPS)",
      description: "Allows selecting high-resolution and 60fps stream presets directly in the Go Live menu",
      default: true,
      onChange: (on) => applyUnlock(on),
   },
   fixLinuxAudio: {
      type: "switch",
      title: "Fix Linux PipeWire soundshare timeout (Error 1001)",
      description: "Skips corked tabs and idle/speech-dispatcher dummy streams so application audio stays alive",
      default: true,
      onChange: (on) => applyAudioFix(on),
   },
   forceEngineOverride: {
      type: "switch",
      title: "Force custom MediaEngine override",
      description: "Advanced: override width, height, FPS, and max bitrate inside PhoenixMediaEngine",
      default: false,
      onChange: (on) => applyOverride(on, settings.overrideSpec),
   },
   overrideSpec: {
      type: "text",
      title: "Custom override spec",
      description: "Format: WxH@FPS or WxH@FPS:KBPS (e.g. 1920x1080@60:8000, 1440p60)",
      default: "1920x1080@60:8000",
      onChange: (spec) => {
         if (settings.forceEngineOverride) applyOverride(true, spec);
      },
   },
});

if (!phoenix.ui.setStreamUnlock) {
   phoenix.log.warn("stream-unlock requires Sunbird Linux Desktop build");
} else {
   applyUnlock(settings.unlockPresets);
   applyAudioFix(settings.fixLinuxAudio);
   applyOverride(settings.forceEngineOverride, settings.overrideSpec);
}
