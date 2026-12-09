#!/bin/bash
# Copyright (c) 2026 PHRANK INDUSTRIES. Noncommercial use only: see LICENSE.md.
# Install or update gneh3 on a Raspberry Pi. Run it as your normal user with sudo:
#     sudo bash install.sh
# It wants the program next to it in dist/ (build it with build.sh on a PC; a Pi Zero
# compiling Rust is a space heater with a progress bar).
# Your screens, settings, password and photos are kept when you run it again to update,
# and moved over from an install made under an old name (deltos or e-ink-pi).
set -euo pipefail

if [ "$(id -u)" -ne 0 ] || [ -z "${SUDO_USER:-}" ] || [ "$SUDO_USER" = root ]; then
    echo "Run this as your normal user with sudo:  sudo bash $0"
    exit 1
fi
USER_NAME="$SUDO_USER"
SOURCE="$(cd "$(dirname "$0")" && pwd)"
APP=/opt/gneh3
DATA=/var/lib/gneh3
PHOTOS=/srv/gneh3/photos
PORT="${GNEH3_PORT:-80}"
BOOT=/boot/firmware
[ -d "$BOOT" ] || BOOT=/boot

case "$(uname -m)" in
    aarch64 | arm64) ARCH=aarch64 ;;
    armv7l | armv8l) ARCH=armv7 ;;
    *)
        echo "This is a $(uname -m). gneh3 runs on a Pi Zero 2 W or newer (64-bit or 32-bit OS)."
        exit 1
        ;;
esac
BINARY=""
for candidate in "$SOURCE/dist/gneh3-$ARCH" "$SOURCE/gneh3-$ARCH"; do
    if [ -f "$candidate" ]; then
        BINARY="$candidate"
        break
    fi
done
if [ -z "$BINARY" ]; then
    echo "Can't find the program: put dist/gneh3-$ARCH next to this script."
    echo "Build it on a PC with build.sh (see the README), then copy the dist folder over."
    exit 1
fi
# The boot partition is FAT and forgets that files can be run, so test a copy.
CHECK="$(mktemp /opt/.gneh3-check.XXXXXX)"
install -m 755 "$BINARY" "$CHECK"
if ! "$CHECK" --version >/dev/null 2>&1; then
    rm -f "$CHECK"
    echo "$BINARY doesn't run on this Pi. Rebuild it with build.sh and copy it over again."
    exit 1
fi
rm -f "$CHECK"

echo "== Installing packages"
apt-get update
DEBIAN_FRONTEND=noninteractive apt-get install -y samba
DEBIAN_FRONTEND=noninteractive apt-get install -y libheif-examples 2>/dev/null \
    || echo "   (iPhone HEIC support not available here; JPG, PNG and WebP still work)"

echo "== Turning on SPI for the display"
raspi-config nonint do_spi 0

# Earlier names: deltos, and before that eink (e-ink-pi). Move their screens, settings,
# password, plugins and photos over, then remove their services and command.
for OLD in deltos eink; do
    if [ -d "/opt/$OLD" ] || [ -e "/etc/systemd/system/$OLD.service" ] || [ -d "/srv/$OLD" ] \
        || { [ -d "/var/lib/$OLD" ] && [ ! -e "$DATA/config.json" ]; }; then
        echo "== Moving the old $OLD install over to gneh3"
        for unit in "$OLD.timer" "$OLD.service" "$OLD-web.service"; do
            systemctl disable --now "$unit" 2>/dev/null || true
            rm -rf "/etc/systemd/system/$unit" "/etc/systemd/system/$unit.d"
        done
        systemctl daemon-reload
        if [ -d "/var/lib/$OLD" ] && [ ! -e "$DATA/config.json" ]; then
            install -d "$DATA"
            cp -a "/var/lib/$OLD/." "$DATA/"
            rm -rf "/var/lib/$OLD"
        fi
        if [ -d "/srv/$OLD" ]; then
            install -d /srv/gneh3
            cp -an "/srv/$OLD/." /srv/gneh3/
            rm -rf "/srv/$OLD"
        fi
        for file in /etc/samba/smb.conf "$DATA/config.json" "$DATA/state.json"; do
            if [ -f "$file" ]; then
                sed -i "s#/srv/$OLD/photos#/srv/gneh3/photos#g" "$file"
            fi
        done
        if [ -d "$DATA" ]; then
            chown -R "$USER_NAME:$USER_NAME" "$DATA"
        fi
        rm -rf "/opt/$OLD" "/usr/local/bin/$OLD"
    fi
done

echo "== Copying the program to $APP"
systemctl stop gneh3-web.service 2>/dev/null || true
rm -rf "$APP"  # start clean, so nothing from an older version is left behind
install -d -m 755 "$APP"
install -m 755 "$BINARY" "$APP/gneh3"

echo "== Folders for settings and photos"
install -d -o "$USER_NAME" -g "$USER_NAME" -m 750 "$DATA" "$DATA/plugins"
install -d -o "$USER_NAME" -g "$USER_NAME" /srv/gneh3 "$PHOTOS"
mkdir -p "$BOOT/photos"
usermod -aG spi,gpio "$USER_NAME"

# The `gneh3` command: runs as the owner of the data folder, whoever calls it.
cat > /usr/local/bin/gneh3 <<'SH'
#!/bin/sh
# gneh3 command line, e.g.:  gneh3 update --force   gneh3 password   gneh3 plugins
DATA=/var/lib/gneh3
OWNER="$(stat -c %U "$DATA")"
if [ "$(id -un)" != "$OWNER" ]; then
    exec sudo -u "$OWNER" "$0" "$@"
fi
export GNEH3_DATA="$DATA"
cd "$DATA" && exec /opt/gneh3/gneh3 "$@"
SH
chmod 755 /usr/local/bin/gneh3

echo "== Settings"
/usr/local/bin/gneh3 init
if [ ! -s "$DATA/auth.json" ]; then
    echo "Choose a password for the web dashboard (at least 8 characters):"
    until /usr/local/bin/gneh3 password; do echo "Let's try that again."; done
fi

echo "== Network folder for photos"
if ! grep -q '^\[photos\]' /etc/samba/smb.conf; then
    cat >> /etc/samba/smb.conf <<CONF

[photos]
   path = $PHOTOS
   valid users = $USER_NAME
   force user = $USER_NAME
   read only = no
   browseable = yes
CONF
fi
if ! pdbedit -L 2>/dev/null | grep -q "^$USER_NAME:"; then
    echo "Choose a password for the network photo folder:"
    smbpasswd -a "$USER_NAME"
fi
systemctl restart smbd

echo "== Services"
COMMON="User=$USER_NAME
SupplementaryGroups=spi gpio
StateDirectory=gneh3
StateDirectoryMode=0750
WorkingDirectory=$DATA
Environment=GNEH3_DATA=$DATA"

cat > /etc/systemd/system/gneh3.service <<UNIT
[Unit]
Description=Draw the next gneh3 screen
Wants=network-online.target
After=network-online.target

[Service]
Type=oneshot
$COMMON
ExecStart=$APP/gneh3 update
# 2 means "updated less than 3 minutes ago, skipped": not a failure.
SuccessExitStatus=2
TimeoutStartSec=300
UNIT

cat > /etc/systemd/system/gneh3.timer <<'UNIT'
[Unit]
Description=Update the gneh3 screen every hour from 6am to 10pm, and after startup

[Timer]
OnBootSec=30s
OnCalendar=*-*-* 06,07,08,09,10,11,12,13,14,15,16,17,18,19,20,21,22:00:00

[Install]
WantedBy=timers.target
UNIT

cat > /etc/systemd/system/gneh3-web.service <<UNIT
[Unit]
Description=gneh3 web dashboard
Wants=network-online.target
After=network-online.target

[Service]
$COMMON
ExecStart=$APP/gneh3 serve --port $PORT
AmbientCapabilities=CAP_NET_BIND_SERVICE
CapabilityBoundingSet=CAP_NET_BIND_SERVICE
NoNewPrivileges=yes
ProtectSystem=full
ProtectHome=read-only
ProtectKernelModules=yes
ProtectControlGroups=yes
RestrictSUIDSGID=yes
LockPersonality=yes
PrivateTmp=yes
UMask=0027
Restart=on-failure
RestartSec=5

[Install]
WantedBy=multi-user.target
UNIT

# Updates from the dashboard. The dashboard (not root) can only leave a one-word note in
# $DATA; this root service wakes up for it, and installs nothing but a release signed with
# the key built into gneh3 that's newer than what's here. See src/update.rs.
cat > /etc/systemd/system/gneh3-upgrade.service <<UNIT
[Unit]
Description=Install a signed gneh3 update when the dashboard asks
Wants=network-online.target
After=network-online.target

[Service]
Type=oneshot
ExecStart=$APP/gneh3 self-update --request $DATA/update-request
StateDirectory=gneh3-update
StateDirectoryMode=0755
UMask=0022
NoNewPrivileges=yes
ProtectSystem=full
ProtectHome=yes
PrivateTmp=yes
ProtectKernelModules=yes
ProtectControlGroups=yes
RestrictSUIDSGID=yes
LockPersonality=yes
TimeoutStartSec=900
UNIT

cat > /etc/systemd/system/gneh3-upgrade.path <<UNIT
[Unit]
Description=Watch for update requests from the gneh3 dashboard

[Path]
PathExists=$DATA/update-request
Unit=gneh3-upgrade.service

[Install]
WantedBy=paths.target
UNIT
rm -f "$DATA/update-request"  # no stale requests from before

systemctl daemon-reload
systemctl enable --now gneh3-upgrade.path
systemctl enable gneh3.timer
systemctl restart gneh3.timer  # starts it now, and picks up any change to the schedule
systemctl enable gneh3-web.service
systemctl restart gneh3-web.service

echo "== Drawing the screen (about 30 seconds; e-paper takes its time)"
systemctl start gneh3.service || echo "   Drawing failed; see:  journalctl -u gneh3 -n 50"

HOST="$(hostname).local"
[ "$PORT" = 80 ] && URL="http://$HOST/" || URL="http://$HOST:$PORT/"
echo
echo "Done."
echo "Dashboard:      $URL   (any user name, your dashboard password)"
echo "Photo folder:   \\\\$HOST\\photos   (user: $USER_NAME)"
echo "Draw now:       gneh3 update --force"
echo "Logs:           journalctl -u gneh3 -u gneh3-web -n 50"
