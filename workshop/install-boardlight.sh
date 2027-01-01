#!/bin/sh
# Run as the service user on BoardLight from a checkout or staging directory.
set -eu
umask 077
test "$(hostname)" = boardlight
cd "$(dirname "$0")"
app="$HOME/.local/lib/cat-cursor-workshop"
cfg="$HOME/.config/cat-cursor-workshop"
data="$HOME/.local/share/cat-cursor-workshop"
units="$HOME/.config/systemd/user"
mkdir -p "$units" "$cfg" "$data" "$app/run"
chmod 700 "$cfg" "$data" "$app"
test -s "$cfg/heron.json" && test "$(stat -c %a "$cfg/heron.json")" = 600 || {
    echo "Provide Heron registration in $cfg/heron.json (0600)" >&2
    exit 1
}
if ! test -x "$app/.venv/bin/python"; then
    uv venv --python /usr/bin/python3 "$app/.venv"
fi
uv pip install --python "$app/.venv/bin/python" -r requirements.txt
"$app/.venv/bin/python" -EsB - "$cfg/heron.json" <<'PY'
from pathlib import Path
from sys import argv
from auth import Heron
client = Heron(Path(argv[1]))
if (client.issuer != "https://user.neko-tail.wang"
        or client.redirect_uri != "https://cc.neko-tail.wang/workshop/auth/callback"
        or client.client_id != "cat-cursor-workshop"):
    raise SystemExit("Expected the production Heron registration for Custom Cursor")
PY
nginx -p "$app/" -c "$PWD/cc.nginx.conf" -t -q
mkdir -p "$app/site"
install -m600 site/*.html site/*.css site/*.png "$app/site/"
install -m600 server.py catalog.py auth.py packages.py pages.py index.html requirements.txt cc.nginx.conf "$app/"
install -m600 cat-cursor-workshop.service cat-cursor-site.service "$units/"
systemctl --user daemon-reload
systemctl --user enable cat-cursor-workshop.service cat-cursor-site.service
systemctl --user restart cat-cursor-workshop.service cat-cursor-site.service
for path in / /workshop/health /workshop/v1/skins /workshop/device; do
    headers=$(curl -fsS --retry 5 --retry-connrefused --retry-delay 1 --noproxy '*' \
        -H 'Host: cc.neko-tail.wang' -H 'X-Forwarded-Proto: https' \
        "http://127.0.0.1:9463$path" -D - -o /dev/null)
    # Check the final proxy response, not just the upstream application.
    expected=strict-origin
    if [ "$path" = / ]; then expected=no-referrer; fi
    policy=$(printf '%s\n' "$headers" | tr -d '\r' | awk 'tolower($1) == "referrer-policy:" {print $2}')
    if [ "$policy" != "$expected" ]; then
        echo "Expected one Referrer-Policy header ($expected) for $path" >&2
        exit 1
    fi
done
