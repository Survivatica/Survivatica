#!/bin/sh
# Install Survivatica for the current user: binary, icon, menu entry, and
# .litematic files opened with it.
#   ./packaging/linux/install.sh [path/to/survivatica]
set -e
here=$(cd "$(dirname "$0")/../.." && pwd)
bin=${1:-$here/target/release/survivatica}
data=${XDG_DATA_HOME:-$HOME/.local/share}
install -Dm755 "$bin" "$HOME/.local/bin/survivatica"
for size in 32 64 128 256 512; do
    install -Dm644 "$here/branding/survivatica-$size.png" "$data/icons/hicolor/${size}x${size}/apps/survivatica.png"
done
install -Dm644 "$here/branding/survivatica.svg" "$data/icons/hicolor/scalable/apps/survivatica.svg"
install -Dm644 "$here/packaging/linux/survivatica.desktop" "$data/applications/survivatica.desktop"
command -v update-desktop-database >/dev/null && update-desktop-database "$data/applications" || true
# .litematic files: MIME type, and Survivatica as the application opening them.
"$HOME/.local/bin/survivatica" --associate || true
echo "Survivatica installed: ~/.local/bin/survivatica and the applications menu."
echo "Double-clicking a .litematic file opens it in Survivatica."
