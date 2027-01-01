"""Exercise the wire protocol, including credential and version boundaries."""

import base64
import http.client
import json
import re
import subprocess
import sys
import tempfile
import threading
import unittest
from concurrent.futures import ThreadPoolExecutor
from hashlib import sha256
from pathlib import Path
from unittest.mock import Mock
from urllib.parse import parse_qs, urlencode, urlsplit

from auth import Heron, Identity, key
from server import LIMIT, Catalog, Workshop


def encode(value):
    return base64.b64encode(json.dumps(value).encode()).decode()


def package(version="1.0.0", **manifest):
    info = {
        "schema": 1,
        "id": "example",
        "name": "Example",
        "version": version,
        "mode": "cel",
    }
    return json.dumps(
        {
            "manifest": info | manifest,
            "files": {
                "model.json": encode(
                    {"parts": [{"id": "ball", "radius": [10, 10, 10]}]}
                )
            },
        }
    ).encode()


class WorkshopTest(unittest.TestCase):
    def setUp(self):
        out = tempfile.TemporaryDirectory()
        self.addCleanup(out.cleanup)
        self.store = Catalog(Path(out.name) / "packages.db")
        config = Path(out.name) / "heron.json"
        config.write_text(
            json.dumps(
                {
                    "issuer": "https://user.neko-tail.wang",
                    "client_id": "cat-cursor-workshop",
                    "client_secret": key(),
                    "redirect_uri": "https://cc.neko-tail.wang/workshop/auth/callback",
                }
            )
        )
        config.chmod(0o600)
        self.heron = Heron(config)
        self.web = self.store.login(
            Identity(self.heron.issuer, "synthetic-alice", "Alice")
        )
        self.alice = self.store.credential(self.web, "web")
        self.http = Workshop(("127.0.0.1", 0), self.store, self.heron)
        self.addCleanup(self.http.server_close)
        threading.Thread(
            target=self.http.serve_forever, args=(0.02,), daemon=True
        ).start()
        self.addCleanup(self.http.shutdown)
        self.key = self.pair(self.alice["id"])

    def pair(self, uid):
        challenge = self.store.start_device()
        self.assertTrue(self.store.decide(challenge["user_code"], uid))
        return self.store.poll(challenge["device_code"])[1]["access_token"]

    def request(self, method="GET", path="/v1/skins/example", body=None, headers=None):
        return self.wire(method, "/workshop" + path, body, headers)[:2]

    def wire(self, method, path, body=None, headers=None):
        conn = http.client.HTTPConnection(*self.http.server_address, timeout=3)
        try:
            conn.request(
                method,
                path,
                body=body,
                headers={"Host": "cc.neko-tail.wang"} | (headers or {}),
            )
            resp = conn.getresponse()
            return resp.status, resp.read(), resp.headers
        finally:
            conn.close()

    def put(self, body):
        return self.request(
            "PUT", body=body, headers={"Authorization": "Bearer " + self.key}
        )

    def test_renaming_the_official_author_keeps_heron_names_and_ownership(self):
        with self.store.db(True) as db:
            db.execute(
                "UPDATE authors SET name='Cat Cursor' WHERE id IN ('cc',?)",
                (self.alice["id"],),
            )
        self.assertEqual(self.put(package())[0], 201)
        store = Catalog(self.store.path)
        with store.db() as db:
            self.assertEqual(
                db.execute("SELECT name FROM authors WHERE id='cc'").fetchone()[0],
                "Custom Cursor",
            )
        self.assertEqual(store.items()[0]["author_id"], self.alice["id"])
        self.assertEqual(store.items()[0]["author"], "Cat Cursor")
        self.assertIn(b"<title>Custom Cursor", self.request(path="/")[1])

    def test_only_health_is_outside_the_mount(self):
        self.assertEqual(
            self.wire("GET", "/health", headers={"Host": "127.0.0.1:9462"})[0], 200
        )
        for path in [
            "/",
            "/auth/login",
            "/device",
            "/account",
            "/v1/skins",
            "/workshops/v1/skins",
            "/workshop//account",
        ]:
            with self.subTest(path=path):
                self.assertEqual(self.wire("GET", path)[0], 404)
        self.assertEqual(self.wire("POST", "/v1/device", b"{}")[0], 404)
        self.assertEqual(self.wire("PUT", "/v1/skins/example", b"{}")[0], 404)
        self.assertEqual(
            self.request(path="/", headers={"Host": "wrong.invalid"})[0], 400
        )
        status, _, headers = self.wire("GET", "/workshop?lang=ja")
        self.assertEqual(status, 303)
        self.assertEqual(headers["Location"], "/workshop/?lang=ja")

    def test_plain_http_cannot_bind_to_a_lan_address(self):
        proc = subprocess.run(
            [
                sys.executable,
                "-B",
                str(Path(__file__).with_name("server.py")),
                "--host",
                "192.168.0.1",
                "--config",
                "not-loaded",
                "--data",
                "not-loaded",
            ],
            check=False,
            capture_output=True,
            timeout=5,
        )
        self.assertEqual(proc.returncode, 2)

    def test_mounted_heron_login_returns_to_device_and_scopes_cookies(self):
        status, html, headers = self.wire("GET", "/workshop/device?code=ABCDEFGH")
        self.assertEqual(status, 200)
        self.assertEqual(headers["Cache-Control"], "no-store")
        link = re.search(rb'href="(/workshop/auth/login[^"]*)"', html)
        self.assertIsNotNone(link)
        login = link.group(1).decode()
        status, _, headers = self.wire("GET", login)
        self.assertEqual(status, 303)
        self.assertEqual(headers["Cache-Control"], "no-store")
        uri = urlsplit(headers["Location"])
        self.assertEqual(uri.netloc, "user.neko-tail.wang")
        self.assertEqual(uri.path, "/oauth2/authorize")
        query = parse_qs(uri.query)
        self.assertEqual(
            query["redirect_uri"], ["https://cc.neko-tail.wang/workshop/auth/callback"]
        )
        callback = "/workshop/auth/callback?" + urlencode(
            {"state": query["state"][0], "code": "synthetic"}
        )
        self.assertEqual(self.wire("GET", callback)[0], 400)
        cookie = headers["Set-Cookie"]
        self.heron.complete = Mock(
            return_value=Identity(self.heron.issuer, "synthetic-alice", "Alice")
        )
        browser = {"Cookie": cookie.split(";")[0]}
        status, _, headers = self.wire("GET", callback, headers=browser)
        self.assertEqual(status, 303)
        self.assertEqual(headers["Location"], "/workshop/device?code=ABCDEFGH")
        self.assertEqual(self.wire("GET", callback, headers=browser)[0], 400)
        cookies = headers.get_all("Set-Cookie")
        for item in [cookie, *cookies]:
            self.assertIn("Path=/workshop/;", item)
            self.assertIn("Secure; HttpOnly; SameSite=Lax", item)
            self.assertNotIn("Domain=", item)
        web = next(c for c in cookies if c.startswith("__Secure-cc-web=")).split(";")[0]
        status, html, headers = self.wire(
            "GET", headers["Location"], headers={"Cookie": web}
        )
        self.assertEqual(status, 200)
        self.assertIn(b'action="/workshop/device"', html)
        self.assertIn(b'value="ABCDEFGH"', html)
        self.assertIn("Path=/workshop/;", headers["Set-Cookie"])
        csrf = re.search(rb'name="csrf" value="([^"]*)"', html).group(1).decode()
        status, _, headers = self.wire(
            "POST",
            "/workshop/revoke",
            urlencode({"csrf": csrf}),
            headers={"Cookie": web, "Origin": "https://cc.neko-tail.wang"},
        )
        self.assertEqual(status, 303)
        self.assertEqual(headers["Location"], "/workshop/account?done=revoked")
        self.assertEqual(self.put(package())[0], 401)

    def test_old_issuer_cannot_login_or_finish_pairing_on_the_public_site(self):
        old = self.store.login(
            Identity("https://test.invalid", "synthetic-alice", "Other")
        )
        old_user = self.store.credential(old, "web")
        body = self.request(
            path="/account", headers={"Cookie": "__Secure-cc-web=" + old}
        )[1]
        self.assertNotIn(old_user["id"].encode(), body)
        device = self.store.start_device()
        self.assertTrue(self.store.decide(device["user_code"], old_user["id"]))
        self.assertEqual(
            self.request(
                "POST",
                "/v1/device/token",
                json.dumps({"device_code": device["device_code"]}),
            )[0],
            410,
        )

    def test_write_requires_token_but_publication_is_readable(self):
        self.assertEqual(self.request(path="/health")[0], 200)
        self.assertEqual(self.request()[0], 404)
        raw = package()
        self.assertEqual(self.request("PUT", body=raw)[0], 401)
        self.assertEqual(
            self.request("PUT", body=raw, headers={"Authorization": "Bearer no"})[0],
            401,
        )
        self.assertEqual(self.put(raw)[0], 201)
        self.assertEqual(self.request(), (200, raw))
        result = json.loads(self.request(path="/v1/skins")[1])
        self.assertEqual(
            result,
            {
                "skins": [
                    {
                        "id": "example",
                        "name": "Example",
                        "mode": "cel",
                        "version": "1.0.0",
                        "bytes": len(raw),
                        "sha256": sha256(raw).hexdigest(),
                        "author": "Alice",
                        "author_id": self.alice["id"],
                        "rating": 0,
                        "ratings": 0,
                        "comments": 0,
                    }
                ]
            },
        )

    def test_retries_immutable_history_and_numeric_order(self):
        self.assertEqual(self.put(package("1.9.0"))[0], 201)
        self.assertEqual(self.put(package("1.9.0"))[0], 200)
        self.assertEqual(self.put(package("1.9.0", name="new"))[0], 409)
        self.assertEqual(self.put(package("1.10.0"))[0], 201)
        self.assertEqual(self.put(package("1.9.9"))[0], 409)
        self.assertEqual(self.request()[1], package("1.10.0"))

    def test_parallel_publications_cannot_lose_a_newer_version(self):
        with ThreadPoolExecutor(max_workers=4) as executor:
            statuses = list(
                executor.map(
                    lambda i: self.put(package(f"1.0.{i}"))[0], [2, 1, 4, 3, 5, 0]
                )
            )
        self.assertTrue(all(code in (201, 409) for code in statuses))
        self.assertEqual(self.request()[1], package("1.0.5"))

    def test_invalid_packages_are_not_kept(self):
        files = [
            {"../model.json": "AA=="},
            {"model.json": "AA"},
            {"model.json": encode([])},
            {"model.json": encode({}), "main.js": "AA=="},
        ]
        invalid = [
            b"",
            b"[]",
            b"{}",
            b'{"files":{},"files":{}}',
            b"\xff",
            package(mode="foo"),
            package(schema=True),
            package(id="../example"),
            package(id="another"),
            package(name="  "),
            package(name="bad\r"),
            package("1.02.0"),
            package("1.2"),
            package("1.0.0-dev"),
        ]
        invalid += [
            json.dumps(json.loads(package()) | {"files": f}).encode() for f in files
        ]
        for bad in invalid:
            with self.subTest(raw=bad):
                self.assertEqual(self.put(bad)[0], 400)
        self.assertEqual(self.request()[0], 404)

    def test_model_limits(self):
        valid = json.loads(package())
        for model in (
            {"parts": []},
            {"parts": [{"id": "ball"}] * 65},
            {"parts": [{"id": "ball"}], "script": "main.js"},
            {"parts": [{"id": "x" * (512 * 1024)}]},
        ):
            valid["files"]["model.json"] = encode(model)
            self.assertEqual(self.put(json.dumps(valid).encode())[0], 400)
        self.assertEqual(self.put(package(previews=["x" * (64 * 1024)]))[0], 400)
        self.assertEqual(self.put(package("18446744073709551616.0.0"))[0], 400)
        self.assertEqual(self.request()[0], 404)

    def test_length_limit_is_checked_before_upload(self):
        headers = {
            "Authorization": "Bearer " + self.key,
            "Content-Length": str(LIMIT + 1),
        }
        self.assertEqual(self.request("PUT", headers=headers)[0], 413)
        self.assertEqual(
            self.request("PUT", headers=headers | {"Transfer-Encoding": "chunked"})[0],
            400,
        )

    def test_names_are_text_in_catalog(self):
        self.assertEqual(self.put(package(name="<b>moon</b>"))[0], 201)
        self.assertIn(b"&lt;b&gt;moon&lt;/b&gt;", self.request(path="/")[1])

    def test_sprite_requires_real_png_and_matching_metadata(self):
        root = Path(__file__).resolve().parents[1] / "examples" / "orbit"
        files = {
            n: base64.b64encode((root / n).read_bytes()).decode()
            for n in ("sprite.png", "sprite.json")
        }
        pkg = {
            "manifest": json.loads((root / "skin.json").read_bytes())
            | {"id": "example"},
            "files": files,
        }
        self.assertEqual(self.put(json.dumps(pkg).encode())[0], 201)
        self.assertEqual(
            self.request(path="/v1/skins/example/sprite.png"),
            (200, (root / "sprite.png").read_bytes()),
        )
        self.assertIn(
            b"/workshop/v1/skins/example/sprite.png", self.request(path="/")[1]
        )
        files["sprite.json"] = encode(
            json.loads((root / "sprite.json").read_bytes()) | {"sheet_width": 1}
        )
        self.assertEqual(self.put(json.dumps(pkg).encode())[0], 400)
        files["sprite.png"] = encode({})
        self.assertEqual(self.put(json.dumps(pkg).encode())[0], 400)

    def form(self, path, session=None, origin=None, **data):
        web = session or self.web
        user = self.store.credential(web, "web")
        data.setdefault("csrf", user["csrf"] if user else "")
        return self.request(
            "POST",
            path,
            urlencode(data),
            {
                "Origin": origin or self.heron.origin,
                "Cookie": "__Secure-cc-web=" + web,
                "Content-Type": "application/x-www-form-urlencoded",
            },
        )[0]

    def test_device_approval_is_explicit_single_use_and_revocable(self):
        status, body = self.request("POST", "/v1/device", b"{}")
        self.assertEqual(status, 200)
        result = json.loads(body)
        self.assertEqual(
            result["verification_uri"], self.heron.origin + "/workshop/device"
        )
        self.assertRegex(result["device_code"], r"^[A-Za-z0-9_-]{43}$")
        code = result["user_code"]
        self.assertRegex(code, r"^[A-Z2-9]{8}$")
        self.assertEqual(
            result["verification_uri_complete"],
            self.heron.origin + "/workshop/device?code=" + code,
        )
        device_code = result["device_code"]

        def poll():
            return self.request(
                "POST", "/v1/device/token", json.dumps({"device_code": device_code})
            )

        status, body, headers = self.wire("GET", "/workshop/device?code=" + code)
        self.assertEqual(status, 200)
        self.assertIn(b"/workshop/auth/login", body)
        self.assertEqual(headers.get_all("Referrer-Policy"), ["strict-origin"])
        self.assertEqual(poll()[0], 202)
        self.assertEqual(json.loads(poll()[1]), {"pending": True})
        self.assertEqual(self.form("/device", code=code, action="allow", csrf=""), 403)
        self.assertEqual(
            self.form("/device", code=code, action="allow", origin="null"), 403
        )
        self.assertEqual(
            self.form(
                "/device", code=code, action="allow", origin="https://example.test"
            ),
            403,
        )
        self.assertEqual(poll()[0], 202)
        self.assertEqual(self.form("/device", code=code, action="allow"), 303)
        status, body = poll()
        self.assertEqual(status, 200)
        result = json.loads(body)
        self.assertEqual(result["author_id"], self.alice["id"])
        self.assertEqual(result["name"], "Alice")
        self.assertEqual(result["token_type"], "Bearer")
        self.assertEqual(result["expires_in"], 2592000)
        self.key = result["access_token"]
        self.assertEqual(poll()[0], 410)
        self.assertEqual(self.put(package())[0], 201)
        self.assertIsNone(self.store.credential(self.key, "web"))
        self.assertEqual(self.form("/revoke"), 303)
        self.assertEqual(self.put(package())[0], 401)
        self.assertEqual(self.form("/logout"), 303)
        self.assertIsNone(self.store.credential(self.web, "web"))

    def test_device_cancellation_and_expiry(self):
        device = self.store.start_device()
        self.assertEqual(
            self.form("/device", code=device["user_code"], action="cancel"), 303
        )
        self.assertEqual(self.store.poll(device["device_code"])[0], 410)
        device = self.store.start_device()
        with self.store.db(True) as db:
            db.execute("UPDATE devices SET expires=1")
        self.assertFalse(self.store.decide(device["user_code"], self.alice["id"]))
        self.assertEqual(self.store.poll(device["device_code"])[0], 410)

    def test_subject_and_issuer_not_display_name_determine_ownership(self):
        original = self.key
        for token in (self.web, "0" * 64):
            self.key = token
            self.assertEqual(self.put(package())[0], 401)
        self.key = original
        self.assertEqual(self.put(package(author="Not me", author_id="cc"))[0], 400)
        self.assertEqual(self.put(package())[0], 201)
        for issuer, sub in (
            (self.heron.issuer, "synthetic-bob"),
            ("https://auth2.invalid", "synthetic-alice"),
        ):
            other = self.store.login(Identity(issuer, sub, "Alice"))
            self.key = self.pair(self.store.credential(other, "web")["id"])
            self.assertEqual(
                self.put(package("1.0.1"))[0],
                403 if issuer == self.heron.issuer else 401,
            )
        again = self.store.login(
            Identity(self.heron.issuer, "synthetic-alice", "Renamed")
        )
        self.assertEqual(self.store.credential(again, "web")["id"], self.alice["id"])
        self.assertEqual(self.store.items()[0]["author"], "Renamed")
        self.assertNotIn(b"synthetic-alice", self.request(path="/v1/skins")[1])
        self.assertNotIn(b"user.neko-tail.wang", self.request(path="/")[1])

    def test_pre_heron_packages_are_reserved(self):
        self.assertEqual(self.put(package())[0], 201)
        with self.store.db(True) as db:
            db.execute("DELETE FROM owners")
        migrated = Catalog(self.store.path)
        self.assertEqual(migrated.items()[0]["author_id"], "cc")
        self.assertEqual(self.put(package("1.0.1"))[0], 403)

    def test_rating_comment_permissions_and_version(self):
        self.assertEqual(self.put(package())[0], 201)
        bob = self.store.login(Identity(self.heron.issuer, "synthetic-bob", "Bob"))
        path = "/skins/example"

        def feedback(action, value, session=None):
            return self.form(path + "/" + action, session, value=value, version="1.0.0")

        self.assertEqual(self.request("POST", path + "/rate", "value=5")[0], 403)
        self.assertEqual(self.form(path + "/rate", value=1, version="9.0.0"), 404)
        self.assertEqual(feedback("rate", 0), 400)
        self.assertEqual(feedback("rate", 6), 400)
        self.assertEqual(feedback("rate", 1), 303)
        self.assertEqual(feedback("rate", 5), 303)
        self.assertEqual(feedback("rate", 4, bob), 303)
        self.assertEqual(feedback("comment", "  "), 400)
        self.assertEqual(feedback("comment", "a" * 1001), 400)
        self.assertEqual(feedback("comment", "<b>yay</b>"), 303)
        self.assertEqual(self.put(package("1.0.1"))[0], 201)
        item = self.store.items()[0]
        self.assertEqual(
            (item["ratings"], item["rating"], item["comments"]), (2, 4.5, 1)
        )
        html = self.request(path=path)[1]
        self.assertIn(b"v1.0.0", html)
        self.assertIn(b"&lt;b&gt;yay&lt;/b&gt;", html)
        self.assertNotIn(b'name="csrf"', html)
        self.assertEqual(feedback("delete", 1, bob), 403)
        self.assertEqual(feedback("delete", 1), 303)
        self.assertEqual(self.store.items()[0]["comments"], 0)

    def test_public_sign_in_uses_neko_tail_in_all_languages(self):
        self.put(package())
        for lang, site, label in (
            ("zh", "index", "登录猫尾"),
            ("ja", "ja", "猫尾にログイン"),
            ("en", "en", "Sign in to Neko Tail"),
        ):
            page = Path(__file__).parent / "site" / f"{site}.html"
            self.assertIn(label, page.read_text())
            self.assertNotIn("heron", page.read_text().lower())
            for path in ("/", "/account", "/device", "/skins/example"):
                with self.subTest(lang=lang, path=path):
                    status, body = self.request(path=f"{path}?lang={lang}")
                    self.assertEqual(status, 200)
                    self.assertIn(f">{label}</a>".encode(), body)
                    self.assertNotIn(b"heron", body.lower())
                    self.assertIn(b"/workshop/auth/login?next=", body)

    def test_pages_in_three_languages(self):
        self.put(package())
        for lang, home in (("zh", "/"), ("en", "/en.html"), ("ja", "/ja.html")):
            for path in ("/", "/account", "/device", "/skins/example"):
                status, body = self.request(
                    path=path + "?lang=" + lang,
                    headers={"Cookie": "__Secure-cc-web=" + self.web},
                )
                self.assertEqual(status, 200)
                self.assertIn(f'<html lang="{lang}">'.encode(), body)
                self.assertIn(self.alice["id"].encode(), body)
                self.assertIn(f'href="{home}"'.encode(), body)
                self.assertIn(b'href="/workshop/"', body)
                for link in re.findall(rb'(?:href|action|src)="(/[^"]*)"', body):
                    self.assertTrue(
                        link in (home.encode(), b"/icon.png?v=cat1")
                        or link.startswith(b"/workshop/"),
                        link,
                    )

    def test_product_page_overrides_a_previously_selected_language(self):
        for lang, page in (("zh", "index"), ("en", "en"), ("ja", "ja")):
            source = Path(__file__).parent / "site" / f"{page}.html"
            link = re.search(r'<a class="workshop" href="([^"]+)"', source.read_text())
            previous = "ja" if lang == "zh" else "zh"
            status, body, _ = self.wire(
                "GET", link[1], headers={"Cookie": "cc-lang=" + previous}
            )
            self.assertEqual(status, 200)
            self.assertIn(f'<html lang="{lang}">'.encode(), body)

    def test_browser_binding_and_return_url(self):
        from server import destination

        self.assertEqual(destination("https://outside.invalid/"), "/")
        self.assertEqual(destination("//outside.invalid/"), "/")
        self.assertEqual(destination("/workshop//outside.invalid/"), "/")
        self.assertEqual(destination("/workshop/../account"), "/")
        self.assertEqual(destination("/device?code=AAAAAAAA"), "/device?code=AAAAAAAA")
        self.assertTrue(
            self.store.remember("state", "browser", "nonce", "verifier", "/")
        )
        self.assertIsNone(self.store.consume("state", "wrong"))
        self.assertEqual(self.store.consume("state", "browser")["nonce"], "nonce")
        self.assertIsNone(self.store.consume("state", "browser"))


if __name__ == "__main__":
    unittest.main()
