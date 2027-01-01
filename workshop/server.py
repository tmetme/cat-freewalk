"""Custom Cursor Workshop behind a local reverse proxy with Heron OIDC sign-in."""

import argparse
import base64
import hashlib
import hmac
import json
import re
import sys
import threading
from http.cookies import CookieError, SimpleCookie
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
from urllib.parse import parse_qs, urlsplit

from auth import MOUNT, Heron, key
from catalog import SESSION_TTL, Catalog
from packages import LIMIT, SKIN

import pages

WEB = "__Secure-cc-web"
LOGIN = "__Secure-cc-login"


def cookie(name, value, age):
    return (
        "Set-Cookie",
        f"{name}={value}; Max-Age={age}; Path={MOUNT}/; Secure; HttpOnly; SameSite=Lax",
    )


def fields(text):
    values = parse_qs(text, max_num_fields=16, keep_blank_values=True, errors="strict")
    if any(len(v) != 1 for v in values.values()):
        raise ValueError("duplicate field")
    return {k: v[0] for k, v in values.items()}


def destination(path):
    path = path.removeprefix(MOUNT)
    return (
        path
        if re.fullmatch(
            rf"/(?:account|skins/{SKIN}|device(?:[?]code=[A-Z2-9]{{8}})?)?", path
        )
        else "/"
    )


class Handler(BaseHTTPRequestHandler):
    server_version = "CustomCursorWorkshop"
    sys_version = ""

    def log_message(self, *args):
        pass

    def parse_request(self):
        if not super().parse_request():
            return False
        read = self.command in ("GET", "HEAD")
        if read and self.path == "/health":
            return True
        if self.headers.get_all("Host") != [self.server.public_host]:
            self.error(400)
            return False
        path, _, query = self.path.partition("?")
        if read and path == MOUNT:
            suffix = "?" + query if query in ("lang=zh", "lang=en", "lang=ja") else ""
            self.redirect("/" + suffix)
            return False
        if not path.startswith(MOUNT + "/") or path.startswith(MOUNT + "//"):
            self.error(404)
            return False
        # Every handler below uses a route local to the workshop. Never
        # infer a public origin or a path prefix from forwarded headers.
        self.path = self.path[len(MOUNT) :]
        return True

    def reply(self, status, data, mime="application/json", headers=()):
        if not isinstance(data, bytes):
            data = json.dumps(data, ensure_ascii=False).encode("utf-8")
        self.send_response(status)
        self.send_header("Content-Length", str(len(data)))
        self.send_header("Content-Type", mime)
        self.send_header("Cache-Control", "no-store")
        self.send_header("Referrer-Policy", "strict-origin")
        self.send_header(
            "Content-Security-Policy",
            "default-src 'none'; img-src 'self'; style-src 'unsafe-inline'; form-action 'self'; frame-ancestors 'none'; base-uri 'none'",
        )
        self.send_header("X-Content-Type-Options", "nosniff")
        for name, value in headers:
            self.send_header(name, value)
        self.end_headers()
        if self.command != "HEAD":
            self.wfile.write(data)

    def error(self, status):
        self.reply(status, {"error": self.responses[status][0]})

    def redirect(self, path, headers=()):
        self.reply(303, b"", headers=[("Location", MOUNT + path), *headers])

    def token(self, name):
        try:
            cookies = SimpleCookie(self.headers.get("Cookie", ""))
            return cookies[name].value if name in cookies else ""
        except CookieError:
            return ""

    def identity(self):
        return self.server.store.credential(
            self.token(WEB), "web", self.server.heron.issuer
        )

    def do_GET(self):
        try:
            url = urlsplit(self.path)
            query = fields(url.query)
        except ValueError:
            return self.error(400)
        store, heron = self.server.store, self.server.heron
        path = url.path
        if path == "/health":
            return self.reply(200, {"ok": True})
        if path == "/v1/skins":
            return self.reply(200, {"skins": store.items()})
        asset = re.fullmatch(f"/v1/skins/({SKIN})(/sprite[.]png)?", path)
        if asset:
            payload = store.download(asset[1])
            if not payload:
                return self.error(404)
            if asset[2]:
                png = json.loads(payload)["files"].get("sprite.png")
                if not png:
                    return self.error(404)
                return self.reply(200, base64.b64decode(png), "image/png")
            return self.reply(
                200,
                payload,
                headers=[
                    ("Content-Disposition", f'attachment; filename="{asset[1]}.ccskin"')
                ],
            )
        if path == "/auth/login":
            uri, state, nonce, verifier = heron.begin()
            browser = key()
            dest = destination(query.get("next", "/"))
            if not store.remember(state, browser, nonce, verifier, dest):
                return self.error(429)
            return self.reply(
                303, b"", headers=[("Location", uri), cookie(LOGIN, browser, 600)]
            )
        if path == "/auth/callback":
            pending = store.consume(query.get("state", ""), self.token(LOGIN))
            if (
                not pending
                or not query.get("code")
                or "error" in query
                or query.get("iss", heron.issuer) != heron.issuer
            ):
                return self.error(400)
            try:
                identity = heron.complete(
                    query["code"], pending["nonce"], pending["verifier"]
                )
            except Exception:  # noqa: BLE001
                # The exception may include provider response bytes or codes.
                return self.error(401)
            store.logout(self.token(WEB))
            session = store.login(identity)
            return self.redirect(
                pending["dest"],
                [cookie(LOGIN, "", 0), cookie(WEB, session, SESSION_TTL)],
            )

        preferred = self.headers.get("Accept-Language", "zh")[:2].lower()
        lang = query.get("lang", self.token("cc-lang") or preferred)
        if lang not in ("zh", "ja", "en"):
            lang = "zh"
        author = self.identity()
        view = pages.Page(lang, author)
        if path == "/":
            body = view.home(store.items(previews=True))
        elif path == "/device":
            code = query.get("code", "")
            if code and not re.fullmatch("[A-Z2-9]{8}", code):
                return self.error(400)
            body = view.device(code)
        elif path == "/account":
            body = view.account(query.get("done", ""))
        elif match := re.fullmatch(f"/skins/({SKIN})", path):
            entries = store.items(previews=True, skin=match[1])
            if not entries:
                return self.error(404)
            before = query.get("before", "9223372036854775807")
            if not re.fullmatch("[0-9]{1,19}", before) or int(before) >= 2**63:
                return self.error(400)
            comments = store.comments(match[1], int(before))
            stars = store.stars(match[1], author["id"]) if author else 0
            body = view.detail(entries[0], comments, stars)
        else:
            return self.error(404)
        self.reply(
            200, body, "text/html; charset=utf-8", [cookie("cc-lang", lang, 2592000)]
        )

    do_HEAD = do_GET

    def body(self, limit):
        length = self.headers.get_all("Content-Length", [])
        if (
            "Transfer-Encoding" in self.headers
            or len(length) != 1
            or not re.fullmatch(r"[0-9]{1,16}", length[0])
        ):
            self.error(400)
            return None
        size = int(length[0])
        if size > limit:
            self.error(413)
            return None
        payload = self.rfile.read(size)
        if len(payload) != size:
            self.error(400)
            return None
        return payload

    def do_POST(self):
        store = self.server.store
        raw = self.body(16384)
        if raw is None:
            return
        if self.path in ("/v1/device", "/v1/device/token"):
            try:
                params = json.loads(raw or b"{}")
            except (ValueError, RecursionError):
                return self.error(400)
            if not isinstance(params, dict):
                return self.error(400)
            if self.path == "/v1/device":
                result = store.start_device()
                if not result:
                    return self.error(429)
                uri = self.server.heron.origin + MOUNT + "/device"
                return self.reply(
                    200,
                    result
                    | {
                        "verification_uri": uri,
                        "verification_uri_complete": uri
                        + "?code="
                        + result["user_code"],
                    },
                )
            device = params.get("device_code")
            if not isinstance(device, str) or not re.fullmatch(
                "[A-Za-z0-9_-]{43}", device
            ):
                return self.error(400)
            return self.reply(*store.poll(device, self.server.heron.issuer))

        user = self.identity()
        if not user or self.headers.get_all("Origin") != [self.server.heron.origin]:
            return self.error(403)
        try:
            form = fields(raw.decode())
        except ValueError:
            return self.error(400)
        if not hmac.compare_digest(
            form.get("csrf", "").encode(), user["csrf"].encode()
        ):
            return self.error(403)
        if self.path == "/logout":
            store.logout(self.token(WEB))
            return self.redirect("/", [cookie(WEB, "", 0)])
        if self.path == "/revoke":
            store.revoke(user["id"])
            return self.redirect("/account?done=revoked")
        if self.path == "/device":
            code = form.get("code", "").strip().upper()
            allow = form.get("action") == "allow"
            if not re.fullmatch("[A-Z2-9]{8}", code) or not store.decide(
                code, user["id"] if allow else None
            ):
                return self.redirect("/account?done=expired")
            return self.redirect(
                "/account?done=" + ("allowed" if allow else "cancelled")
            )
        if match := re.fullmatch(f"/skins/({SKIN})/(rate|comment|delete)", self.path):
            status = store.feedback(
                match[1],
                user["id"],
                match[2],
                form.get("value", ""),
                form.get("version", ""),
            )
            return (
                self.redirect("/skins/" + match[1])
                if status == 200
                else self.error(status)
            )
        self.error(404)

    def do_PUT(self):
        match = re.fullmatch(f"/v1/skins/({SKIN})", self.path)
        if not match:
            return self.error(404)
        tokens = self.headers.get_all("Authorization", [])
        token = (
            re.fullmatch("Bearer ([A-Za-z0-9_-]{43})", tokens[0])
            if len(tokens) == 1
            else None
        )
        author = token and self.server.store.credential(
            token[1], "desktop", self.server.heron.issuer
        )
        if not author:
            return self.error(401)
        # Bound peak memory while parsing Base64 packages.
        with self.server.uploads:
            payload = self.body(LIMIT)
            if payload is None:
                return
            status = self.server.store.publish(match[1], payload, author["id"])
        if status >= 400:
            return self.error(status)
        self.reply(
            status, {"id": match[1], "sha256": hashlib.sha256(payload).hexdigest()}
        )


class Workshop(ThreadingHTTPServer):
    def __init__(self, address, store, heron):
        if address[0] != "127.0.0.1":
            raise ValueError("bind the workshop to loopback only")
        self.store = store
        self.heron = heron
        self.public_host = urlsplit(heron.origin).netloc
        self.workers = threading.BoundedSemaphore(8)
        self.uploads = threading.BoundedSemaphore(2)
        super().__init__(address, Handler)

    def handle_error(self, request, client_address):
        # Never let request data or provider exceptions reach journald.
        print("Workshop request failed", file=sys.stderr)

    def process_request(self, conn, client_address):
        if self.workers.acquire(blocking=False):
            super().process_request(conn, client_address)
        else:
            self.shutdown_request(conn)

    def process_request_thread(self, conn, client_address):
        try:
            super().process_request_thread(conn, client_address)
        finally:
            self.workers.release()

    def finish_request(self, conn, addr):
        conn.settimeout(12)
        try:
            super().finish_request(conn, addr)
        except (ConnectionError, TimeoutError):
            pass


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--host", choices=["127.0.0.1"], default="127.0.0.1")
    ap.add_argument("--port", type=int, default=9462)
    ap.add_argument("--config", type=Path, required=True)
    ap.add_argument("--data", type=Path, required=True)
    args = ap.parse_args()
    heron = Heron(args.config / "heron.json")
    store = Catalog(args.data / "packages.db")
    with Workshop((args.host, args.port), store, heron) as server:
        server.serve_forever()


if __name__ == "__main__":
    main()
