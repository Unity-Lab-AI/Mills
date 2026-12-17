#!/bin/sh
# Give the hub's Work runs root on this server (Sponge, 2026-11-24: "we should be able to do virtually anything that
# we would be able to do, if we were running claude or jcode locally": DNS / domains, nginx, certbot, bringing sites
# up and down, deploying new projects). Run ONCE, as root:
#
#   sudo sh deploy/grant-work-root.sh [user] [--scoped]
#
# user      the account the hub runs as (default: gee).
# --scoped  instead of everything: nginx (test, reload, its site files), certbot, systemctl, the web roots and the
#           package manager only. Without it, the account may run any command as root without a password.
#
# It writes /etc/sudoers.d/viberoller-<user> (checked with visudo before it is put in place), then waits for a quiet
# moment (no Work run, no reply in progress on live or dev) and restarts both hubs, so their runs start without the
# NoNewPrivileges flag (removed from the units in VibeRoller 5.83.0). Undo: rm /etc/sudoers.d/viberoller-<user>.
set -eu
USER_NAME=gee; SCOPED=0
for a in "$@"; do case "$a" in --scoped) SCOPED=1 ;; -*) echo "unknown option $a" >&2; exit 1 ;; *) USER_NAME=$a ;; esac; done
[ "$(id -u)" = 0 ] || { echo "run it as root: sudo sh $0 $*" >&2; exit 1; }
id "$USER_NAME" >/dev/null 2>&1 || { echo "no such account: $USER_NAME" >&2; exit 1; }
F=/etc/sudoers.d/viberoller-$USER_NAME
TMP=$(mktemp)
if [ "$SCOPED" = 1 ]; then
  cat > "$TMP" <<EOF
# VibeRoller Work runs (deploy/grant-work-root.sh --scoped): the server's web administration, without a password
Cmnd_Alias VR_WEB = /usr/sbin/nginx, /usr/bin/certbot, /usr/bin/systemctl, /usr/bin/journalctl, /usr/bin/tee /etc/nginx/*, /usr/bin/cp * /etc/nginx/*, /usr/bin/ln -s* /etc/nginx/*, /usr/bin/rm /etc/nginx/*, /usr/bin/mkdir -p /var/www/*, /usr/bin/chown * /var/www/*, /usr/bin/apt-get, /usr/bin/apt
$USER_NAME ALL=(root) NOPASSWD: VR_WEB
EOF
else
  cat > "$TMP" <<EOF
# VibeRoller Work runs (deploy/grant-work-root.sh): any command as root, without a password (Sponge, 2026-11-24)
$USER_NAME ALL=(ALL) NOPASSWD: ALL
EOF
fi
visudo -cf "$TMP" >/dev/null || { echo "the sudoers file did not check out; nothing changed" >&2; rm -f "$TMP"; exit 1; }
install -m 0440 -o root -g root "$TMP" "$F"; rm -f "$TMP"
echo "wrote $F ($( [ "$SCOPED" = 1 ] && echo scoped || echo full ))"
UID_N=$(id -u "$USER_NAME")
as_user() { su -s /bin/sh "$USER_NAME" -c "XDG_RUNTIME_DIR=/run/user/$UID_N $*"; }
# a quiet moment on both hubs: /api/status says busy:false (asked from the server itself), at most 30 minutes
for port in 7777 7778; do
  i=0
  while [ $i -lt 180 ]; do
    s=$(curl -fsS --max-time 5 "http://127.0.0.1:$port/api/status" 2>/dev/null || echo '{}')
    case "$s" in *'"busy":true'*) sleep 10; i=$((i+1)) ;; *) break ;; esac
  done
done
as_user "systemctl --user daemon-reload"
for u in viberoller-dev-hub viberoller-hub; do as_user "systemctl --user restart $u" && echo "restarted $u"; done
echo "done: Work runs started from now on may use sudo. Check: in a Work run, sudo -n true && echo ok"
