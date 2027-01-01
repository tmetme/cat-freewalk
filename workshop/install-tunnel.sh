#!/bin/sh
# Install a named, locally managed tunnel. DNS is an explicit separate step.
set -eu
umask 077
test "$(hostname)" = boardlight
cd "$(dirname "$0")"
cfg="$HOME/.config/cat-cursor-workshop"
units="$HOME/.config/systemd/user"
test "$(stat -c %a "$cfg/tunnel.json")" = 600
systemctl --user is-active --quiet cat-cursor-site.service
curl -fsS --noproxy '*' -H 'Host: cc.neko-tail.wang' -H 'X-Forwarded-Proto: https' \
    http://127.0.0.1:9463/workshop/health -o /dev/null
candidate=$(mktemp "$cfg/tmp.XXXXXXXX.yml")
trap 'rm -f -- "$candidate"' EXIT
python3 - "$cfg/tunnel.json" >"$candidate" <<'PY'
import json
import sys
import uuid
from pathlib import Path

path = Path(sys.argv[1])
tunnel = uuid.UUID(json.loads(path.read_bytes())["TunnelID"])
print(f"""tunnel: {tunnel}
credentials-file: {path}
metrics: 127.0.0.1:20468
ingress:
  - hostname: cc.neko-tail.wang
    service: http://127.0.0.1:9463
  - service: http_status:404""")
PY
cloudflared tunnel --config "$candidate" ingress validate
if cmp -s "$candidate" "$cfg/tunnel.yml" &&
    cmp -s cat-cursor-tunnel.service "$units/cat-cursor-tunnel.service"; then
    systemctl --user enable --now cat-cursor-tunnel
else
    mv "$candidate" "$cfg/tunnel.yml"
    install -m600 cat-cursor-tunnel.service "$units/"
    systemctl --user daemon-reload
    systemctl --user enable cat-cursor-tunnel
    systemctl --user restart cat-cursor-tunnel
fi
curl -fsS --noproxy '*' --retry 12 --retry-delay 1 --retry-connrefused --retry-all-errors \
    http://127.0.0.1:20468/ready -o /dev/null
systemctl --user is-active cat-cursor-tunnel
