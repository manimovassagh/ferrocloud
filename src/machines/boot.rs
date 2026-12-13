//! What a machine runs as its first process: on the first boot, its user
//! (with the key it was given) and its user data, run once if it's a
//! script; then it stays up until it's stopped.

/// Where the boot files are put in the machine.
pub const DIR: &str = "/var/lib/ferrocloud";

/// The boot script, for `sh`: nothing in it needs more than a shell.
pub const SCRIPT: &str = r#"#!/bin/sh
dir=/var/lib/ferrocloud
trap 'echo "ferrocloud: shutting down"; exit 0' TERM INT
if [ ! -e "$dir/booted" ]; then
  : > "$dir/booted"
  user=""
  [ -s "$dir/user" ] && read -r user < "$dir/user"
  if [ -n "$user" ] && ! grep -q "^$user:" /etc/passwd; then
    shell=/bin/sh
    [ -x /bin/bash ] && shell=/bin/bash
    if ! useradd -m -s "$shell" "$user" >/dev/null 2>&1 && ! adduser -D -s "$shell" "$user" >/dev/null 2>&1; then
      # No tool for it (Amazon Linux's image has none): written by hand.
      uid=1000
      while grep -q "^[^:]*:[^:]*:$uid:" /etc/passwd; do uid=$((uid + 1)); done
      echo "$user:x:$uid:$uid::/home/$user:$shell" >> /etc/passwd
      grep -q "^$user:" /etc/group || echo "$user:x:$uid:" >> /etc/group
      mkdir -p "/home/$user"
      chown "$uid:$uid" "/home/$user"
    fi
  fi
  if [ -n "$user" ] && [ -s "$dir/authorized_keys" ]; then
    mkdir -p "/home/$user/.ssh"
    cp "$dir/authorized_keys" "/home/$user/.ssh/authorized_keys"
    chmod 700 "/home/$user/.ssh"
    chmod 600 "/home/$user/.ssh/authorized_keys"
    chown -R "$user:" "/home/$user/.ssh" 2>/dev/null
  fi
  if [ -s "$dir/user-data" ]; then
    first=""
    read -r first < "$dir/user-data"
    case "$first" in
      '#!'*)
        echo "ferrocloud: running user data"
        chmod +x "$dir/user-data"
        "$dir/user-data"
        echo "ferrocloud: user data finished with exit code $?"
        ;;
      *)
        echo "ferrocloud: user data isn't a script (it doesn't start with #!), so it isn't run"
        ;;
    esac
  fi
fi
echo "ferrocloud: instance is up"
while :; do
  sleep 86400 &
  wait $!
done
"#;
