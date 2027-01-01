# What the panel runs on the server, as root. It arrives through ssh each time, so nothing stays installed.
#   sh -c "$this" stroma VERB NAME ...      secrets only come through stdin, never as arguments.
set -eu
cd /
umask 077
verb=$1 name=$2
shift 2
home=/opt/stroma/$name unit=stroma-$name
ram=/run/stroma/$name/vars disk=$home/vars.cred

say() { printf '%s=%s\n' "$1" "$2"; }
stop() { printf '%s\n' "$1" >&2; exit 1; }
mode() { cat "$home/mode" 2>/dev/null || echo disk; }

# One `NAME=base64` in each line.
read_vars() {
  if [ -f "$ram" ]; then cat "$ram"; elif [ -f "$disk" ]; then systemd-creds decrypt --name=vars "$disk" -; fi
}

# The names that the server had before it restarted and does not have now.
lost() {
  [ "$(mode)" = ram ] && [ -f "$home/names" ] || return 0
  have=$(read_vars | cut -d= -f1)
  while read -r k; do printf '%s\n' "$have" | grep -qxF -- "$k" || printf '%s\n' "$k"; done < "$home/names"
}

# Adds the lines of stdin to what is stored. `-NAME` takes one out.
merge_vars() {
  how=$1 old=$(read_vars) new=$(cat)
  gone=$(lost)
  all=$(printf '%s\n' "$old" "$new" | awk '/^-/ { delete v[substr($0, 2)]; next } /=/ { k = substr($0, 1, index($0, "=") - 1); v[k] = substr($0, index($0, "=") + 1) } END { for (k in v) print k "=" v[k] }' | LC_ALL=C sort)
  mkdir -p "$home" && chmod 755 /opt/stroma "$home"
  if [ "$how" = ram ]; then
    mkdir -p "${ram%/*}"
    printf '%s\n' "$all" > "$ram.new" && mv -f "$ram.new" "$ram"
    rm -f "$disk"
  else
    command -v systemd-creds >/dev/null || stop "Este servidor es viejo y no sabe guardar variables cifradas. Elige que vivan solo en memoria."
    printf '%s\n' "$all" | systemd-creds encrypt --name=vars - "$disk.new" && mv -f "$disk.new" "$disk"
    rm -f "$ram"
  fi
  printf '%s\n' "$how" > "$home/mode"
  # Only the names, to know which ones to ask for after a restart. `-NAME` says that one is no longer needed...
  { [ "$how" != ram ] || [ -z "$gone" ] || printf '%s\n' "$gone"; printf '%s\n' "$all" | cut -d= -f1; } | LC_ALL=C sort -u > "$home/names.new"
  printf '%s\n' "$new" | sed -n 's/^-//p' | grep -vxFf - "$home/names.new" > "$home/names" || cp "$home/names.new" "$home/names"
  rm -f "$home/names.new"
}

service() { # DESCRIPTION, then the lines of its own
  if [ "$(mode)" = ram ]; then only="ConditionPathExists=$ram" load="LoadCredential=vars:$ram"; else only= load="LoadCredentialEncrypted=vars:$disk"; fi
  cat <<EOF
[Unit]
Description=$1
Wants=network-online.target
After=network-online.target postgresql.service
StartLimitIntervalSec=0
$only
[Service]
$load
Environment=STROMA_LOG=json
User=$unit
DynamicUser=yes
StateDirectory=$unit
WorkingDirectory=%S/$unit
NoNewPrivileges=yes
ProtectSystem=strict
ProtectHome=yes
PrivateDevices=yes
ProtectProc=invisible
LimitCORE=0
MemorySwapMax=0
$2
EOF
}

write_units() {
  cat > "$home/start" <<'EOF'
#!/bin/sh
# Gives the program its variables, which systemd leaves in a private folder in memory, and what came next to it.
here=${1%/*}
[ ! -d "$here/islas" ] || export ISLAS="$here/islas"
[ ! -d "$here/migraciones" ] || ln -sfn "$here/migraciones" migraciones
while IFS= read -r l; do
  v=$(printf %s "${l#*=}" | base64 -d; echo x)
  export "${l%%=*}=${v%x}"
done < "$CREDENTIALS_DIRECTORY/vars"
exec "$@"
EOF
  chmod 755 "$home/start"
  service "$name (Stroma)" "ExecStart=$home/start $home/current/app serve
Restart=always
RestartSec=2
TimeoutStopSec=35
[Install]
WantedBy=multi-user.target" > "/etc/systemd/system/$unit.service"
  service "$name: tablas" "Type=oneshot
ExecStart=$home/start $home/next/app db migrate" > "/etc/systemd/system/$unit-tables.service"
  chmod 644 "/etc/systemd/system/$unit.service" "/etc/systemd/system/$unit-tables.service"
  systemctl daemon-reload
}

last_words() { journalctl -u "$1" -n 15 -o cat --no-pager | grep -v "^$1.service:" >&2 || true; }

# Restarts the program and waits until it answers. Another program on the same port must not pass for it.
healthy() {
  systemctl restart "$unit" || return 1
  i=0
  while [ $i -lt 30 ]; do
    sleep 0.5
    i=$((i + 1))
    [ "$(curl -s -o /dev/null -m 2 -w '%{http_code}' "http://127.0.0.1:$1/up" || true)" = 200 ] || continue
    sleep 1
    [ "$(systemctl is-active "$unit")" = active ] && return 0
  done
  return 1
}

case $verb in
check)
  say os "$(uname -s)" && say arch "$(uname -m)"
  say libc "$(getconf GNU_LIBC_VERSION 2>/dev/null | cut -d' ' -f2)"
  say systemd "$(systemctl --version 2>/dev/null | awk 'NR == 1 { print $2 }')"
  say postgres "$(command -v psql >/dev/null && echo yes || echo no)"
  say curl "$(command -v curl >/dev/null && echo yes || echo no)"
  say disk_mb "$(df -Pm / | awk 'NR == 2 { print $4 }')"
  say memory_mb "$(awk '/MemAvailable/ { print int($2 / 1024) }' /proc/meminfo)"
  say now "$(date +%s)"
  say mode "$(mode)"
  say state "$(systemctl is-active "$unit" 2>/dev/null || true)"
  since=$(systemctl show "$unit" -p ActiveEnterTimestamp --value 2>/dev/null || true)
  [ -z "$since" ] || say since "$(date -d "$since" +%s 2>/dev/null || true)"
  used=$(systemctl show "$unit" -p MemoryCurrent --value 2>/dev/null || true)
  say used "$used"
  if [ -d "$home" ]; then
    [ "$(mode)" != ram ] || [ -f "$ram" ] || say locked yes
    current=$(readlink "$home/current" 2>/dev/null || true)
    say current "${current##*/}"
    [ ! -f "$home/database" ] || say own_database yes
    for k in $(read_vars | cut -d= -f1); do say var "$k"; done
    for k in $(lost); do say lost "$k"; done
    for r in $(ls -r "$home/releases" 2>/dev/null); do say release "$r|$(cat "$home/releases/$r/about" 2>/dev/null || true)"; done
    echo "--log--"
    journalctl -u "$unit" --since -30min -n 3000 -o short-unix --no-pager 2>/dev/null | cut -d' ' -f1,4- || true
  fi
  ;;
vars) # disk|ram, with the changes in stdin
  merge_vars "$1"
  [ ! -e "$home/current" ] || write_units
  ;;
database)
  command -v psql >/dev/null || stop "En el servidor no hay PostgreSQL."
  asks() { runuser -u postgres -- psql -tAqv ON_ERROR_STOP=1; }
  pass=$(od -An -tx1 -N24 /dev/urandom | tr -d ' \n')
  if [ -f "$home/database" ]; then
    # It is ours: a new password, because nobody knows the old one...
    printf "ALTER ROLE \"%s\" PASSWORD '%s';\n" "$name" "$pass" | asks
  else
    [ -z "$(echo "SELECT 1 FROM pg_roles WHERE rolname = '$name' UNION SELECT 1 FROM pg_database WHERE datname = '$name'" | asks)" ] || stop "Ya hay una base o un usuario llamado $name, y no lo toqué. Escribe tú BASE_URL."
    printf "CREATE ROLE \"%s\" LOGIN PASSWORD '%s';\nCREATE DATABASE \"%s\" OWNER \"%s\";\n" "$name" "$pass" "$name" "$name" | asks
    mkdir -p "$home" && touch "$home/database"
  fi
  printf 'BASE_URL=%s\n' "$(printf 'postgres://%s:%s@127.0.0.1:5432/%s?sslmode=disable' "$name" "$pass" "$name" | base64 -w0)" | merge_vars "$1"
  ;;
upload) # SHA-256 and what it brings, with the package in stdin
  id=$(date -u +%Y%m%d-%H%M%S)
  to=$home/releases/$id
  mkdir -p "$to" && chmod 755 /opt/stroma "$home" "$home/releases" "$to"
  trap 'rm -rf "$to"' EXIT
  cat > "$to/package"
  [ "$(sha256sum < "$to/package" | cut -d' ' -f1)" = "$1" ] || stop "El programa llegó incompleto."
  tar -xzf "$to/package" -C "$to" --no-same-owner --no-same-permissions
  rm "$to/package"
  [ -f "$to/app" ] && [ ! -L "$to/app" ] || stop "El paquete no trae un programa."
  chmod -R a+rX,go-w "$to" && chmod 755 "$to/app"
  printf '%s\n' "$2" > "$to/about"
  why=$(runuser -u nobody -- "$to/app" --help 2>&1 >/dev/null) || stop "El programa no corre en este servidor: $why"
  trap - EXIT
  echo "$id"
  ;;
activate) # RELEASE PORT tables|keep
  [ -x "$home/releases/$1/app" ] || stop "Esa versión ya no está en el servidor."
  write_units
  before=$(readlink "$home/current" 2>/dev/null || true)
  if [ "$3" = tables ]; then
    ln -sfn "releases/$1" "$home/next"
    systemctl start "$unit-tables" || { last_words "$unit-tables"; [ "$before" = "releases/$1" ] || rm -rf "$home/releases/$1"; stop "No se pudieron crear las tablas. Sigue la versión de antes."; }
  fi
  ln -sfn "releases/$1" "$home/current"
  systemctl enable -q "$unit"
  if ! healthy "$2"; then
    last_words "$unit"
    [ "$before" = "releases/$1" ] || rm -rf "$home/releases/$1"
    [ -n "$before" ] || { systemctl disable -q --now "$unit"; rm -f "$home/current"; stop "La versión nueva no respondió, y no hay una anterior. Quedó apagada."; }
    ln -sfn "$before" "$home/current"
    healthy "$2" || stop "La versión nueva no respondió, y la de antes tampoco."
    stop "La versión nueva no respondió. Volvió la de antes."
  fi
  ls -r "$home/releases" | tail -n +6 | while read -r old; do [ "$old" = "$1" ] || rm -rf "$home/releases/$old"; done
  ;;
restart) # PORT
  healthy "$1" || { last_words "$unit"; stop "El programa no respondió después de reiniciar."; }
  ;;
off) systemctl disable -q --now "$unit" ;;
*) stop "?" ;;
esac
