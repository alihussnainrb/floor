#!/usr/bin/env bash
# Lets GitHub Actions deploy Floor to this server, and nothing else (run once, as root):
#   - a `floordeploy` user that can't log in, whose one SSH key runs only floor-deploy-ssh;
#   - sudo for exactly `floor-deploy upgrade` and `floor-deploy full`.
#
#   sudo ./setup-deploy-access.sh "<the deploy key's public line>"
#
# The private half goes in the repository's FLOOR_DEPLOY_KEY secret (docs/server.md).
set -euo pipefail
[ "$(id -u)" -eq 0 ] || { echo "run as root" >&2; exit 1; }
pub="${1:?give the public line of the deploy key}"
case "$pub" in ssh-ed25519\ *|ssh-rsa\ *|ecdsa-sha2-*) ;; *) echo "that isn't a public key line" >&2; exit 1 ;; esac

id floordeploy >/dev/null 2>&1 || useradd --system --create-home --home-dir /var/lib/floordeploy --shell /bin/sh floordeploy
passwd -l floordeploy >/dev/null

install -m 0755 /dev/stdin /usr/local/sbin/floor-deploy-ssh <<'EOF'
#!/bin/sh
# The deploy key's forced command: only a deploy, with the release on standard input.
case "$SSH_ORIGINAL_COMMAND" in
    upgrade|full) exec sudo -n /usr/local/sbin/floor-deploy "$SSH_ORIGINAL_COMMAND" ;;
    *) echo "floor-deploy-ssh: upgrade or full" >&2; exit 2 ;;
esac
EOF

install -d -m 0700 -o floordeploy -g floordeploy /var/lib/floordeploy/.ssh
printf 'command="/usr/local/sbin/floor-deploy-ssh",restrict %s\n' "$pub" > /var/lib/floordeploy/.ssh/authorized_keys
chown floordeploy:floordeploy /var/lib/floordeploy/.ssh/authorized_keys
chmod 0600 /var/lib/floordeploy/.ssh/authorized_keys

cat > /etc/sudoers.d/floordeploy <<'EOF'
floordeploy ALL=(root) NOPASSWD: /usr/local/sbin/floor-deploy upgrade, /usr/local/sbin/floor-deploy full
EOF
chmod 0440 /etc/sudoers.d/floordeploy
visudo -cf /etc/sudoers.d/floordeploy >/dev/null
echo "floordeploy can deploy; its key does nothing else"
