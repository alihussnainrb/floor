#!/usr/bin/env bash
# Undoes sandbox-setup.sh: the test floord, the app and migration units, the polkit rules, the
# floor user and /var/lib/floor, /opt/floor-test. polkitd stays installed.
# Run:  sudo bash deploy/dev/sandbox-teardown.sh
set -uo pipefail
systemctl stop floord-test.service 2>/dev/null
for u in $(systemctl list-units 'floor-app@*' 'floor-migrate@*' --all --plain --no-legend | awk '{print $1}'); do
    systemctl stop "$u"
done
rm -f /etc/systemd/system/floord-test.service /etc/systemd/system/floor-app@.service \
    /etc/systemd/system/floor-migrate@.service /etc/polkit-1/rules.d/49-floord-test.rules \
    /etc/polkit-1/rules.d/50-floor-apps.rules
systemctl daemon-reload
rm -rf /var/lib/floor /opt/floor-test
id floor >/dev/null 2>&1 && userdel floor
echo "removed"
