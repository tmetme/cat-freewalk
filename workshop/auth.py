"""Heron OpenID Connect. Provider tokens never leave this process."""

import hmac
import json
import secrets
from dataclasses import dataclass
from pathlib import Path
from urllib.parse import quote_plus, urlsplit

import jwt
import requests
from oauthlib.oauth2 import WebApplicationClient


@dataclass(frozen=True)
class Identity:
    issuer: str
    subject: str
    name: str


def key():
    return secrets.token_urlsafe(32)


HEADERS = {"User-Agent": "CustomCursorWorkshop/1.0 (Heron OIDC)"}
MOUNT = "/workshop"


class Heron:
    def __init__(self, path: Path):
        if path.stat().st_mode & 0o077:
            raise ValueError("heron.json requires permissions 0600")
        config = json.loads(path.read_text(encoding="utf-8"))
        self.client_id = config["client_id"]
        self.secret = config["client_secret"]
        self.issuer = config["issuer"]
        self.redirect_uri = config["redirect_uri"]
        # Browsers send a bare origin on POST. The OIDC provider and
        # device workflow need the complete externally mounted URL.
        callback = MOUNT + "/auth/callback"
        self.origin = self.redirect_uri.removesuffix(callback)
        for value in (self.issuer, self.origin):
            parsed = urlsplit(value)
            if (
                parsed.scheme != "https"
                or not parsed.hostname
                or parsed.username is not None
                or value != f"https://{parsed.netloc}"
            ):
                raise ValueError("invalid HTTPS origin")
        if (
            not self.secret
            or not self.client_id
            or self.redirect_uri != self.origin + callback
        ):
            raise ValueError("invalid Heron client settings")
        # Use the registered Heron endpoints, never a URI taken from an ID token.
        self.keys = jwt.PyJWKClient(
            self.issuer + "/oauth2/jwks", headers=HEADERS, timeout=6
        )

    def begin(self):
        client = WebApplicationClient(self.client_id)
        verifier = client.create_code_verifier(64)
        challenge = client.create_code_challenge(verifier, "S256")
        state, nonce = key(), key()
        uri = client.prepare_request_uri(
            self.issuer + "/oauth2/authorize",
            redirect_uri=self.redirect_uri,
            scope=["openid", "profile"],
            state=state,
            nonce=nonce,
            code_challenge=challenge,
            code_challenge_method="S256",
        )
        return uri, state, nonce, verifier

    @staticmethod
    def _request(method, url, **kwargs):
        with requests.Session() as session:
            session.trust_env = False
            session.headers.update(HEADERS)
            response = session.request(
                method, url, allow_redirects=False, timeout=7, **kwargs
            )
            if response.status_code != 200:
                raise ValueError("Heron request failed")
            return response.json()

    def complete(self, code, nonce, verifier):
        form = WebApplicationClient(self.client_id).prepare_request_body(
            code=code,
            redirect_uri=self.redirect_uri,
            include_client_id=False,
            code_verifier=verifier,
        )
        tokens = self._request(
            "POST",
            self.issuer + "/oauth2/token",
            auth=(quote_plus(self.client_id), quote_plus(self.secret)),
            headers={"Content-Type": "application/x-www-form-urlencoded"},
            data=form,
        )
        token = tokens["id_token"]
        if (
            tokens["token_type"].lower() != "bearer"
            or jwt.get_unverified_header(token).get("alg") != "RS256"
        ):
            raise ValueError("unexpected token type")
        public = self.keys.get_signing_key_from_jwt(token)
        claims = jwt.decode(
            token,
            public.key,
            algorithms=["RS256"],
            issuer=self.issuer,
            audience=self.client_id,
            leeway=15,
            options={
                "require": ["iss", "sub", "iat", "exp", "aud", "nonce"],
            },
        )
        if not claims["sub"] or not hmac.compare_digest(claims["nonce"], nonce):
            raise ValueError("invalid identity")
        if claims.get("azp", self.client_id) != self.client_id or (
            isinstance(claims["aud"], list)
            and len(claims["aud"]) > 1
            and "azp" not in claims
        ):
            raise ValueError("invalid authorized party")
        profile = self._request(
            "GET",
            self.issuer + "/oauth2/userinfo",
            headers={"Authorization": "Bearer " + tokens["access_token"]},
        )
        if profile["sub"] != claims["sub"]:
            raise ValueError("inconsistent identity")
        name = profile.get("name") or ""
        if not isinstance(name, str) or not name.isprintable():
            name = ""
        return Identity(self.issuer, claims["sub"], name.strip()[:64] or "Neko Tail")
