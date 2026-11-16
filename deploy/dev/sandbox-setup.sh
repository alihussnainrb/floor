#!/usr/bin/env bash
# Sets up WSL (or a Linux laptop) like a Floor server for apps, to test deploys in their real
# sandbox: the floor user, floor-app@ and floor-migrate@, the polkit rule, and a test floord
# (floord-test.service, as floor) you can restart without sudo. Undo it with
# sandbox-teardown.sh. Run once:  sudo bash deploy/dev/sandbox-setup.sh
set -euo pipefail
here=$(cd "$(dirname "$0")/../server" && pwd)
me=${SUDO_USER:?run it with sudo, as yourself}

echo "== polkit (systemctl's authorization for a floord that isn't root)"
command -v pkaction >/dev/null || apt-get install -y -q polkitd

echo "== the floor user and its folders, as install.sh makes them"
id floor >/dev/null 2>&1 || useradd --system --home-dir /var/lib/floor --shell /usr/sbin/nologin floor
install -d -m 0750 -o floor -g floor /var/lib/floor /var/lib/floor/apps /var/lib/floor/releases

echo "== the app and migration units, and the rule that lets floor start them"
install -m 0644 "$here/systemd/floor-app@.service" /etc/systemd/system/floor-app@.service
install -m 0644 "$here/systemd/floor-migrate@.service" /etc/systemd/system/floor-migrate@.service
install -d -m 0755 /etc/polkit-1/rules.d
install -m 0644 "$here/config/floor-apps.rules" /etc/polkit-1/rules.d/50-floor-apps.rules

echo "== a test floord: its binary and config in /opt/floor-test, which $me may replace"
install -d -m 0755 -o "$me" -g "$me" /opt/floor-test
cat > /etc/systemd/system/floord-test.service <<EOF
# A test floord running as floor, like floord.service on a server (deploy/dev/sandbox-setup.sh).
[Unit]
Description=Floor (test floord for the app sandbox)
After=network-online.target

[Service]
User=floor
Group=floor
SupplementaryGroups=systemd-journal
ExecStart=/opt/floor-test/floord --config /opt/floor-test/floord.toml
WorkingDirectory=/var/lib/floor
RuntimeDirectory=floor
RuntimeDirectoryMode=0755
Restart=no
NoNewPrivileges=yes
ProtectSystem=strict
ProtectHome=yes
PrivateTmp=yes
ReadWritePaths=/var/lib/floor
EOF
cat > /etc/polkit-1/rules.d/49-floord-test.rules <<EOF
// $me may start, stop and restart floord-test.service, and no other unit (sandbox-setup.sh).
polkit.addRule(function (action, subject) {
    if (action.id == "org.freedesktop.systemd1.manage-units" && subject.user == "$me"
        && action.lookup("unit") == "floord-test.service") {
        return polkit.Result.YES;
    }
});
EOF
systemctl daemon-reload
systemctl restart polkit 2>/dev/null || systemctl restart polkitd 2>/dev/null || true
echo "done: $me can now run deploy/dev's sandbox test without sudo"
