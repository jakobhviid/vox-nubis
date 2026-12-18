# Which lab Nextcloud a script works on, and its ports. Sourced by up.sh, seed.sh, down.sh, tunnel.sh,
# browser-peer.sh and run-in-lab.sh, after lib/erebus.sh.
#
#   lab_instance "$@"     reads --hpb from the arguments; the others are left in ARGS
#
# Sets NAME (the instance), HPB (true when it runs the High Performance Backend), NC_PORT, TURN_PORT, SIGNALING_PORT,
# PUSH_PORT and ENV_FILE. The same port means the same thing on this host (through tunnel.sh) and in the instance, where
# Nextcloud, coturn, the signaling server and the push server listen on it: so http://127.0.0.1:$NC_PORT is Nextcloud from this host, from
# the instance itself, and from the containers of the stack that run on its network (the signaling server, the browser
# peer).
#
#                       NC_INSTANCE          NC_PORT  TURN_PORT  SIGNALING_PORT  PUSH_PORT  env file
#   (default)           ind-vox-nc-1         8280     3478       -               8282       .env.local
#   --hpb               ind-vox-nc-hpb-1     8290     3488       8291            8292       .env.hpb.local
#   NC_INSTANCE=<name>  <name>               8280     3478       8281 (--hpb)    8282       .env.<name>.local
#
# NC_PORT, NC_TURN_PORT, NC_SIGNALING_PORT and NC_PUSH_PORT override the ports; another instance needs ports of its
# own.

lab_instance() {
  HPB=false
  ARGS=()
  local argument
  for argument in "$@"; do
    case $argument in
      --hpb) HPB=true ;;
      *) ARGS+=("$argument") ;;
    esac
  done
  if $HPB; then
    NAME=${NC_INSTANCE:-ind-vox-nc-hpb-1}
    [ "$NAME" = ind-vox-nc-hpb-1 ] && NC_PORT=${NC_PORT:-8290}
  else
    NAME=${NC_INSTANCE:-ind-vox-nc-1}
  fi
  NC_PORT=${NC_PORT:-8280}
  TURN_PORT=${NC_TURN_PORT:-$((3478 + NC_PORT - 8280))}
  SIGNALING_PORT=${NC_SIGNALING_PORT:-$((NC_PORT + 1))}
  PUSH_PORT=${NC_PUSH_PORT:-$((NC_PORT + 2))}
  case "$NAME" in ind-vox-nc-*) ;; *) die "NC_INSTANCE must be an ind-vox-nc-* name, not '$NAME'" ;; esac
  case "$NAME" in
    ind-vox-nc-1) ENV_FILE=$HERE/.env.local ;;
    ind-vox-nc-hpb-1) ENV_FILE=$HERE/.env.hpb.local ;;
    *) ENV_FILE=$HERE/.env.$NAME.local ;;
  esac
}

# The ports an instance was built with, as it keeps them in /opt/nc/.env (an instance built before ports were kept
# there has the defaults). Sets NC_PORT, TURN_PORT, SIGNALING_PORT (empty without the HPB), PUSH_PORT (empty without
# Client Push), and HPB.
instance_ports() {
  local values
  values=$(inc exec --project lab "$NAME" -- sh -c 'cat /opt/nc/.env 2>/dev/null' </dev/null) || return 1
  NC_PORT=$(sed -n 's/^NC_PORT=//p' <<<"$values"); NC_PORT=${NC_PORT:-8280}
  TURN_PORT=$(sed -n 's/^TURN_PORT=//p' <<<"$values")
  SIGNALING_PORT=$(sed -n 's/^SIGNALING_PORT=//p' <<<"$values")
  PUSH_PORT=$(sed -n 's/^PUSH_PORT=//p' <<<"$values")
  if grep -q '^COMPOSE_PROFILES=hpb' <<<"$values"; then HPB=true; else HPB=false; fi
}

in_ct() { inc exec --project lab "$NAME" -- "$@" </dev/null; }

# Push the stack's files to /opt/nc in the instance: the compose files, seed-container.sh, Janus's and the browser
# peer's build contexts.
push_stack() {
  in_ct mkdir -p /opt/nc
  tar -C "$HERE" -cf - docker-compose.yml docker-compose.calls.yml docker-compose.push.yml seed-container.sh janus browser-peer |
    inc exec --project lab "$NAME" -- tar -xf - --no-same-owner -C /opt/nc
}

# Write the env file from the instance's state: NEXTCLOUD_URL, then seed-container.sh env.
write_env() {
  local mask
  mask=$(umask); umask 077
  {
    echo "NEXTCLOUD_URL=http://127.0.0.1:$NC_PORT"
    in_ct bash /opt/nc/seed-container.sh env
  } > "$ENV_FILE.tmp"
  umask "$mask"
  mv "$ENV_FILE.tmp" "$ENV_FILE"
  step "wrote $(basename "$ENV_FILE")"
}
