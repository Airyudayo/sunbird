# Vibe Code Prompt for AI Coding Assistants

Copy and paste the prompt below into **Antigravity**, **Claude Code**, **Cursor**, **Codex**, or any terminal-capable AI agent to let it set up, customize, debug, or build **Sunbird + Discord Phoenix** for you automatically.

```text
You are helping me set up, customize, or maintain Discord Phoenix with Sunbird on Linux x86_64 using the fork:
https://github.com/AtelierMizumi/sunbird (branch: linux-patches).

Key architecture facts (do NOT assume Electron/BetterDiscord):
1. Discord Phoenix is a native Rust GPUI desktop client (NOT Electron). BetterDiscord JS plugins cannot be loaded directly.
2. Sunbird injects `libphoenix.so` via `LD_PRELOAD` and runs TypeScript/JS plugins inside QuickJS (`crates/runtime` + `crates/runtime-desktop`), exposing `phoenix.*` APIs defined in `crates/runtime/phoenix.d.ts`.
3. This fork includes:
   - `crates/sigs/src/locate/stream_engine.rs`: engine vtable locator (`stream_quality_vtable`), with preset unlock handled by upstream `locate/stream.rs`
   - `crates/runtime-desktop/src/stream_override.rs`: runtime-toggleable Go Live 1080p/1440p/Source 60FPS unlock (`set_preset_unlock`, `set_engine_override`)
   - `crates/runtime-desktop/src/soundshare_fix.rs`: PipeWire `Error: 1001` fix hooking `pa_context_get_sink_input_info{,_list}` to filter corked (`corked != 0`), `speech-dispatcher*`, and `pulse.idle.timeout` sinks
   - `plugins/stream-unlock`: standard Sunbird plugin exposing toggles in Settings → Sunbird → Plugins
   - `packaging/arch/PKGBUILD`: Arch Linux package (`sunbird-phoenix-bin`)
   - `scripts/install-linux.sh`: generic Linux one-line installer
   - `scripts/sunbird-stats.sh`: live Go Live encoder/bitrate/FPS diagnostic HUD

First, inspect my system (distro, display server/launcher like Niri/Hyprland/KDE/GNOME, where my Discord Phoenix AppImage/binary lives, and whether `libphoenix.so` is already installed).
Then ask me or proceed with what I want:
- Option A (Install / Fix Launcher): Install via `packaging/arch/PKGBUILD` (`makepkg -si`) on Arch-based distros or `scripts/install-linux.sh` on other distros, and lock `~/.local/share/applications/com.discord.libdiscord.desktop` (`chmod 444`) so the AppImage never bypasses `LD_PRELOAD`.
- Option B (Vibe-code a new Sunbird plugin): Read `AGENTS.md`, `crates/runtime/phoenix.d.ts`, and `plugins/stream-unlock/src/index.ts`, write a new plugin under `plugins/<name>/`, bundle it with `esbuild` (`node web/tools/bundle-plugins.ts`), and install it to `~/.local/share/discord-phoenix/sunbird/plugins/`.
- Option C (Update after Discord Phoenix updates): Clone `AtelierMizumi/sunbird`, mount/extract the new `discord-phoenix` binary, run `cargo run -p sigscan -- <path-to-discord-phoenix> check`, update any broken locator in `crates/sigs/src/locate/stream_engine.rs`, verify with `cargo clippy -p phoenix-sigs -p phoenix-runtime-desktop -- -D warnings` and `cargo test -p phoenix-runtime -p phoenix-runtime-desktop -p phoenix-ui-desktop`, and rebuild `cargo build --release -p phoenix-loader`.

Safety rules:
- Never expose or log Discord tokens, `.env`, or `~/.ssh/*`.
- Never kill an active Discord voice call without asking first.
- Verify real command outputs before claiming success.
```
