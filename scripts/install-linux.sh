#!/usr/bin/env bash
# One-line installer for AtelierMizumi/sunbird on Linux x86_64:
#   curl -fsSL https://github.com/AtelierMizumi/sunbird/releases/latest/download/install-linux.sh | bash
#   curl -fsSL https://github.com/AtelierMizumi/sunbird/releases/latest/download/install-linux.sh | bash -s -- /path/to/Discord.AppImage
#   curl -fsSL https://github.com/AtelierMizumi/sunbird/releases/latest/download/install-linux.sh | bash -s -- --uninstall
set -euo pipefail

REPO="${SUNBIRD_REPO:-AtelierMizumi/sunbird}"
RELEASE_BASE="${SUNBIRD_RELEASE_URL:-https://github.com/$REPO/releases/latest/download}"
DATA="${XDG_DATA_HOME:-$HOME/.local/share}"
HOME_DIR="$DATA/sunbird"
PLUGIN_DIR="${LIBDISCORD_DATA_DIR:-$DATA/discord-phoenix}/sunbird/plugins"
SUNBIRD_DESKTOP="$DATA/applications/sunbird.desktop"
PHOENIX_DESKTOP="$DATA/applications/com.discord.libdiscord.desktop"

if [ "${1:-}" = "--uninstall" ]; then
  chmod 644 "$PHOENIX_DESKTOP" 2>/dev/null || true
  rm -rf "$HOME_DIR" "$SUNBIRD_DESKTOP" "$HOME/.local/bin/sunbird-stats"
  command -v update-desktop-database >/dev/null && update-desktop-database "$DATA/applications" || true
  echo "Sunbird uninstalled. Discord Phoenix's AppImage was not modified."
  exit 0
fi

DISCORD="${1:-}"
if [ -z "$DISCORD" ]; then
  DISCORD="$(command -v discord-phoenix 2>/dev/null || true)"
fi
if [ -z "$DISCORD" ] && [ -x "$HOME_DIR/app/usr/bin/discord-phoenix" ]; then
  DISCORD="$HOME_DIR/app/usr/bin/discord-phoenix"
fi
if [ -z "$DISCORD" ]; then
  DISCORD="$(ls -t \
    "$PWD"/*[Dd]iscord*.AppImage "$PWD"/*[Pp]hoenix*.AppImage "$PWD"/*[Ss]unbird*.AppImage \
    "$HOME"/Applications/*[Dd]iscord*.AppImage "$HOME"/Applications/*[Pp]hoenix*.AppImage "$HOME"/Applications/*[Ss]unbird*.AppImage \
    "$HOME"/Downloads/*[Dd]iscord*.AppImage "$HOME"/Downloads/*[Pp]hoenix*.AppImage "$HOME"/Downloads/*[Ss]unbird*.AppImage \
    "$HOME"/Desktop/*[Dd]iscord*.AppImage "$HOME"/Desktop/*[Ss]unbird*.AppImage \
    2>/dev/null | head -n 1 || true)"
fi
if [ -z "$DISCORD" ] || [ ! -f "$DISCORD" ]; then
  cat >&2 <<'EOF'
Could not find Discord Phoenix AppImage.
Download Linux x64 AppImage first (e.g. into ~/Applications/discord-desktop-linux-x64.AppImage),
then re-run with its path:
  curl -fsSL https://github.com/AtelierMizumi/sunbird/releases/latest/download/install-linux.sh | bash -s -- ~/Applications/discord-desktop-linux-x64.AppImage
EOF
  exit 1
fi

DISCORD="$(realpath "$DISCORD")"
chmod +x "$DISCORD"
echo "Using Discord Phoenix at: $DISCORD"

mkdir -p "$HOME_DIR" "$PLUGIN_DIR" "$DATA/applications" "$HOME/.local/bin"

echo "Downloading libphoenix-linux-x86_64.so from $RELEASE_BASE ..."
curl -fsSL -o "$HOME_DIR/libphoenix.so.tmp" "$RELEASE_BASE/libphoenix-linux-x86_64.so"
mv -f "$HOME_DIR/libphoenix.so.tmp" "$HOME_DIR/libphoenix.so"

echo "Downloading stream-unlock plugin ..."
curl -fsSL -o "$PLUGIN_DIR/stream-unlock.js" "$RELEASE_BASE/stream-unlock.js" || true

echo "Downloading sunbird-stats helper ..."
if curl -fsSL -o "$HOME_DIR/sunbird-stats" "$RELEASE_BASE/sunbird-stats"; then
  chmod +x "$HOME_DIR/sunbird-stats"
  ln -sf "$HOME_DIR/sunbird-stats" "$HOME/.local/bin/sunbird-stats"
fi

cat > "$HOME_DIR/sunbird" <<EOF
#!/usr/bin/env bash
set -euo pipefail
DISCORD=$(printf '%q' "$DISCORD")
LIB=$(printf '%q' "$HOME_DIR/libphoenix.so")

# Restart uninjected discord-phoenix if running
for p in /proc/[0-9]*; do
  if [ "\$(cat "\$p/comm" 2>/dev/null || true)" = "discord-phoenix" ]; then
    if ! grep -q libphoenix "\$p/maps" 2>/dev/null; then
      kill "\${p#/proc/}" 2>/dev/null || true
    fi
  fi
done
sleep 0.4

export LD_PRELOAD="\$LIB\${LD_PRELOAD:+:\$LD_PRELOAD}"
exec "\$DISCORD" "\$@"
EOF
chmod +x "$HOME_DIR/sunbird"

cat > "$SUNBIRD_DESKTOP" <<EOF
[Desktop Entry]
Type=Application
Name=Sunbird (Discord Phoenix)
Comment=Discord Phoenix with Sunbird (Go Live Unlock + PipeWire Audio Fix)
Exec=$HOME_DIR/sunbird %U
Icon=discord
Terminal=false
Categories=Network;InstantMessaging;
EOF

# Patch and lock Discord Phoenix's own desktop entry so launchers (Niri/KDE/GNOME)
# always launch via Sunbird instead of bypassing LD_PRELOAD.
chmod 644 "$PHOENIX_DESKTOP" 2>/dev/null || true
cat > "$PHOENIX_DESKTOP" <<EOF
[Desktop Entry]
Type=Application
Name=Discord Phoenix
GenericName=Internet Messenger
Comment=Discord Phoenix with Sunbird
Exec=$HOME_DIR/sunbird %u
TryExec=$HOME_DIR/sunbird
Icon=com.discord.libdiscord
StartupWMClass=com.discord.libdiscord
Categories=Network;InstantMessaging;
StartupNotify=true
Terminal=false
EOF
chmod 444 "$PHOENIX_DESKTOP"

command -v update-desktop-database >/dev/null && update-desktop-database "$DATA/applications" || true
echo "Done! Launch 'Discord Phoenix' or 'Sunbird (Discord Phoenix)' from your app menu."
