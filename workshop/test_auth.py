"""Run the Heron protocol without a real account or external connections."""

import json
import tempfile
import time
import unittest
from pathlib import Path
from types import SimpleNamespace
from unittest.mock import Mock
from urllib.parse import parse_qs, urlsplit

import jwt
from auth import Heron, Identity, key
from cryptography.hazmat.primitives.asymmetric import rsa


class HeronTest(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.signing_key = rsa.generate_private_key(public_exponent=65537, key_size=2048)

    def setUp(self):
        with tempfile.TemporaryDirectory() as directory:
            config = Path(directory) / "heron.json"
            config.write_text(
                json.dumps(
                    {
                        "issuer": "https://user.neko-tail.wang",
                        "client_id": "workshop",
                        "client_secret": key(),
                        "redirect_uri": "https://cc.neko-tail.wang/workshop/auth/callback",
                    }
                )
            )
            config.chmod(0o600)
            try:
                self.client = Heron(config)
            except ValueError as exc:
                self.fail(f"the public Heron registration must be accepted: {exc}")
        self.client.keys = Mock()
        self.client.keys.get_signing_key_from_jwt.return_value = SimpleNamespace(
            key=self.signing_key.public_key()
        )
        self.nonce = key()
        self.verifier = key()
        now = int(time.time())
        self.claims = {
            "iss": self.client.issuer,
            "sub": "synthetic",
            "aud": "workshop",
            "iat": now,
            "exp": now + 300,
            "nonce": self.nonce,
        }
        self.profile = {"sub": "synthetic", "name": "Alice"}

    def test_callback_stays_on_the_workshop_mount(self):
        with tempfile.TemporaryDirectory() as directory:
            config = Path(directory) / "heron.json"
            for callback in (
                "https://cc.neko-tail.wang/auth/callback",
                "https://cc.neko-tail.wang/another/workshop/auth/callback",
                "https://cc.neko-tail.wang@other.invalid/workshop/auth/callback",
                "http://cc.neko-tail.wang/workshop/auth/callback",
                "https://cc.neko-tail.wang/workshop/auth/callback?test",
            ):
                config.write_text(
                    json.dumps(
                        {
                            "issuer": self.client.issuer,
                            "client_id": self.client.client_id,
                            "client_secret": self.client.secret,
                            "redirect_uri": callback,
                        }
                    )
                )
                config.chmod(0o600)
                with self.subTest(callback=callback), self.assertRaises(ValueError):
                    Heron(config)

    def complete(self):
        token = jwt.encode(self.claims, self.signing_key, algorithm="RS256")
        self.client._request = Mock(
            side_effect=[
                {"id_token": token, "token_type": "Bearer", "access_token": key()},
                self.profile,
            ]
        )
        return self.client.complete(key(), self.nonce, self.verifier)

    def test_pkce_and_verified_profile(self):
        uri, state, nonce, verifier = self.client.begin()
        query = parse_qs(urlsplit(uri).query)
        self.assertEqual(self.client.origin, "https://cc.neko-tail.wang")
        self.assertEqual(urlsplit(uri).netloc, "user.neko-tail.wang")
        self.assertEqual(urlsplit(uri).path, "/oauth2/authorize")
        self.assertEqual(
            query["redirect_uri"], ["https://cc.neko-tail.wang/workshop/auth/callback"]
        )
        self.assertEqual(query["response_type"], ["code"])
        self.assertEqual(query["state"], [state])
        self.assertEqual(query["nonce"], [nonce])
        self.assertEqual(query["code_challenge_method"], ["S256"])
        self.assertEqual(query["scope"], ["openid profile"])
        self.assertNotIn(verifier, uri)
        self.assertNotIn(self.client.secret, uri)
        self.assertEqual(
            self.complete(), Identity(self.client.issuer, "synthetic", "Alice")
        )
        post, get = self.client._request.call_args_list
        self.assertEqual(post.args, ("POST", self.client.issuer + "/oauth2/token"))
        self.assertEqual(
            parse_qs(post.kwargs["data"])["code_verifier"], [self.verifier]
        )
        self.assertEqual(
            parse_qs(post.kwargs["data"])["redirect_uri"], query["redirect_uri"]
        )
        self.assertNotIn(self.client.secret, post.kwargs["data"])
        self.assertEqual(get.args, ("GET", self.client.issuer + "/oauth2/userinfo"))

    def test_invalid_claims_and_subject(self):
        original = self.claims.copy()
        for update in (
            {"exp": 1},
            {"iss": "https://other.invalid"},
            {"aud": "another"},
            {"nonce": key()},
            {"azp": "another"},
            {"aud": ["another", "workshop"]},
            {"sub": "mismatch"},
        ):
            self.claims = original | update
            with (
                self.subTest(field=next(iter(update))),
                self.assertRaises((ValueError, jwt.InvalidTokenError)),
            ):
                self.complete()

    def test_invalid_signature(self):
        another = rsa.generate_private_key(public_exponent=65537, key_size=2048)
        self.client.keys.get_signing_key_from_jwt.return_value = SimpleNamespace(
            key=another.public_key()
        )
        with self.assertRaises(jwt.InvalidSignatureError):
            self.complete()

    def test_display_name_is_bounded_and_has_no_fallback_to_subject(self):
        self.profile["name"] = "A" * 100
        self.assertEqual(self.complete().name, "A" * 64)
        self.profile["name"] = "bad\n"
        self.assertEqual(self.complete().name, "Neko Tail")
        del self.profile["name"]
        self.assertEqual(self.complete().name, "Neko Tail")
