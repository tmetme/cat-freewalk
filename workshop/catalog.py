"""SQLite catalog. Each write that depends on prior state is serialized."""

import hashlib
import json
import secrets
import sqlite3
import time
from contextlib import contextmanager

from auth import key
from packages import validate, version

DEVICE_TTL = 600
TOKEN_TTL = 30 * 86400
SESSION_TTL = 12 * 3600


def digest(text):
    return hashlib.sha256(text.encode()).hexdigest()


def now():
    return int(time.time())


class Catalog:
    def __init__(self, path):
        self.path = path
        with self.db(True) as db:
            db.execute("""CREATE TABLE IF NOT EXISTS skins (
                id TEXT NOT NULL, name TEXT NOT NULL, mode TEXT NOT NULL,
                version TEXT NOT NULL, sha256 TEXT NOT NULL, preview TEXT,
                package BLOB NOT NULL, UNIQUE(id, version))""")
            db.execute("""CREATE TABLE IF NOT EXISTS authors (
                id TEXT PRIMARY KEY, issuer TEXT NOT NULL, subject TEXT NOT NULL,
                name TEXT NOT NULL, UNIQUE(issuer,subject))""")
            db.execute("""INSERT INTO authors VALUES ('cc','','','Custom Cursor')
                ON CONFLICT(id) DO UPDATE SET name=excluded.name
                WHERE issuer='' AND subject='' AND name<>excluded.name""")
            db.execute("""CREATE TABLE IF NOT EXISTS owners (
                skin TEXT PRIMARY KEY, author TEXT NOT NULL REFERENCES authors(id))""")
            # Every package that predates the first authenticated publication
            # is reserved to the service and cannot be claimed by signing in.
            db.execute(
                "INSERT OR IGNORE INTO owners SELECT DISTINCT id, 'cc' FROM skins"
            )
            db.execute("""CREATE TABLE IF NOT EXISTS logins (
                state TEXT PRIMARY KEY, browser TEXT NOT NULL, nonce TEXT NOT NULL,
                verifier TEXT NOT NULL, dest TEXT NOT NULL, expires INTEGER NOT NULL)""")
            db.execute("""CREATE TABLE IF NOT EXISTS credentials (
                hash TEXT PRIMARY KEY, kind TEXT NOT NULL, author TEXT NOT NULL REFERENCES authors(id),
                csrf TEXT NOT NULL, expires INTEGER NOT NULL)""")
            db.execute("""CREATE TABLE IF NOT EXISTS devices (
                hash TEXT PRIMARY KEY, code TEXT UNIQUE NOT NULL, author TEXT REFERENCES authors(id),
                expires INTEGER NOT NULL)""")
            db.execute("""CREATE TABLE IF NOT EXISTS ratings (
                skin TEXT NOT NULL REFERENCES owners(skin), author TEXT NOT NULL REFERENCES authors(id),
                stars INTEGER NOT NULL CHECK (stars BETWEEN 1 AND 5), version TEXT NOT NULL,
                PRIMARY KEY(skin,author))""")
            db.execute("""CREATE TABLE IF NOT EXISTS comments (
                id INTEGER PRIMARY KEY AUTOINCREMENT, skin TEXT NOT NULL REFERENCES owners(skin),
                author TEXT NOT NULL REFERENCES authors(id), text TEXT NOT NULL, version TEXT NOT NULL,
                created INTEGER NOT NULL)""")
            db.execute("CREATE INDEX IF NOT EXISTS comment_skin ON comments(skin,id)")

    @contextmanager
    def db(self, write=False):
        con = sqlite3.connect(self.path, timeout=6)
        con.row_factory = sqlite3.Row
        try:
            con.execute("PRAGMA foreign_keys=ON")
            if write:
                con.execute("BEGIN IMMEDIATE")
            with con:
                yield con
        finally:
            con.close()

    @staticmethod
    def cleanup(db):
        for table in ("logins", "credentials", "devices"):
            db.execute(f"DELETE FROM {table} WHERE expires<=?", (now(),))

    def remember(self, state, browser, nonce, verifier, dest):
        with self.db(True) as db:
            self.cleanup(db)
            if db.execute("SELECT count(*) FROM logins").fetchone()[0] >= 256:
                return False
            db.execute(
                "INSERT INTO logins VALUES(?,?,?,?,?,?)",
                (digest(state), digest(browser), nonce, verifier, dest, now() + 600),
            )
            return True

    def consume(self, state, browser):
        with self.db(True) as db:
            return db.execute(
                """DELETE FROM logins WHERE state=? AND browser=? AND expires>?
                RETURNING nonce,verifier,dest""",
                (digest(state), digest(browser), now()),
            ).fetchone()

    @staticmethod
    def issue(db, author, kind, ttl):
        raw = key()
        db.execute(
            "INSERT INTO credentials VALUES(?,?,?,?,?)",
            (digest(raw), kind, author, key(), now() + ttl),
        )
        return raw

    def login(self, identity):
        with self.db(True) as db:
            author = db.execute(
                """INSERT INTO authors VALUES(?,?,?,?)
                ON CONFLICT(issuer,subject) DO UPDATE SET name=excluded.name RETURNING id""",
                (
                    secrets.token_hex(6),
                    identity.issuer,
                    identity.subject,
                    identity.name,
                ),
            ).fetchone()[0]
            return self.issue(db, author, "web", SESSION_TTL)

    def credential(self, token, kind, issuer=None):
        if not token:
            return None
        with self.db() as db:
            return db.execute(
                """SELECT a.id,a.name,c.csrf FROM credentials c
                JOIN authors a ON a.id=c.author WHERE c.hash=? AND kind=? AND expires>?
                AND (? IS NULL OR a.issuer=?)""",
                (digest(token), kind, now(), issuer, issuer),
            ).fetchone()

    def logout(self, token):
        with self.db(True) as db:
            db.execute(
                "DELETE FROM credentials WHERE hash=? AND kind='web'", (digest(token),)
            )

    def revoke(self, author):
        with self.db(True) as db:
            db.execute(
                "DELETE FROM credentials WHERE author=? AND kind='desktop'", (author,)
            )
            db.execute("DELETE FROM devices WHERE author=?", (author,))

    def start_device(self):
        alphabet = "ABCDEFGHJKLMNPQRSTUVWXYZ23456789"
        code = "".join(secrets.choice(alphabet) for _ in range(8))
        raw = key()
        with self.db(True) as db:
            self.cleanup(db)
            if db.execute("SELECT count(*) FROM devices").fetchone()[0] >= 256:
                return None
            db.execute(
                "INSERT INTO devices VALUES (?,?,NULL,?)",
                (digest(raw), code, now() + DEVICE_TTL),
            )
        return {
            "device_code": raw,
            "user_code": code,
            "expires_in": DEVICE_TTL,
            "interval": 3,
        }

    def decide(self, code, author):
        with self.db(True) as db:
            if author:
                stmt = "UPDATE devices SET author=? WHERE code=? AND expires>? AND author IS NULL"
                return bool(db.execute(stmt, (author, code, now())).rowcount)
            return bool(
                db.execute(
                    "DELETE FROM devices WHERE code=? AND author IS NULL", (code,)
                ).rowcount
            )

    def poll(self, raw, issuer=None):
        with self.db(True) as db:
            row = db.execute(
                """SELECT d.author,a.name,a.issuer FROM devices d
                LEFT JOIN authors a ON a.id=d.author WHERE d.hash=? AND d.expires>?""",
                (digest(raw), now()),
            ).fetchone()
            if not row:
                return 410, {"error": "expired"}
            author = row["author"]
            if author is None:
                return 202, {"pending": True}
            db.execute("DELETE FROM devices WHERE hash=?", (digest(raw),))
            if issuer is not None and row["issuer"] != issuer:
                return 410, {"error": "expired"}
            return 200, {
                "access_token": self.issue(db, author, "desktop", TOKEN_TTL),
                "token_type": "Bearer",
                "expires_in": TOKEN_TTL,
                "author_id": author,
                "name": row["name"],
            }

    def publish(self, skin_id, raw, author):
        try:
            info, preview = validate(skin_id, raw)
        except (ValueError, TypeError, KeyError, RecursionError, OverflowError):
            return 400
        checksum = hashlib.sha256(raw).hexdigest()
        with self.db(True) as db:
            db.execute("INSERT OR IGNORE INTO owners VALUES (?,?)", (skin_id, author))
            owner = db.execute(
                "SELECT author FROM owners WHERE skin=?", (skin_id,)
            ).fetchone()[0]
            if owner != author or owner == "cc":
                return 403
            previous = db.execute(
                "SELECT version,sha256 FROM skins WHERE id=? ORDER BY rowid DESC LIMIT 1",
                (skin_id,),
            ).fetchone()
            if previous and version(info["version"]) <= version(previous[0]):
                return 200 if checksum == previous[1] else 409
            db.execute(
                "INSERT INTO skins VALUES (?,?,?,?,?,?,?)",
                (
                    skin_id,
                    info["name"],
                    info["mode"],
                    info["version"],
                    checksum,
                    json.dumps(preview),
                    raw,
                ),
            )
            return 201

    def items(self, previews=False, skin=None):
        extra = ",s.preview" if previews else ""
        with self.db() as db:
            rows = db.execute(
                f"""SELECT s.id,s.name,s.mode,s.version,s.sha256,length(s.package) AS bytes,
                a.name AS author,a.id AS author_id,COALESCE(round(avg(r.stars),2),0) AS rating,
                count(r.stars) AS ratings,(SELECT count(*) FROM comments c WHERE c.skin=s.id) AS comments
                {extra} FROM skins s JOIN owners o ON o.skin=s.id JOIN authors a ON o.author=a.id
                LEFT JOIN ratings r ON r.skin=s.id WHERE s.rowid IN
                (SELECT max(rowid) FROM skins GROUP BY id) AND (? IS NULL OR s.id=?)
                GROUP BY s.id ORDER BY s.id""",
                (skin, skin),
            )
            return [dict(row) for row in rows]

    def download(self, skin_id):
        with self.db() as db:
            row = db.execute(
                "SELECT package FROM skins WHERE id=? ORDER BY rowid DESC LIMIT 1",
                (skin_id,),
            ).fetchone()
            return row[0] if row else None

    def feedback(self, skin_id, author, action, value, release):
        with self.db(True) as db:
            if action == "delete":
                deleted = db.execute(
                    "DELETE FROM comments WHERE id=? AND author=? AND skin=?",
                    (value, author, skin_id),
                )
                return 200 if deleted.rowcount else 403
            # Record the published version actually displayed to the reviewer.
            if not db.execute(
                "SELECT 1 FROM skins WHERE id=? AND version=?", (skin_id, release)
            ).fetchone():
                return 404
            if action == "rate" and value in ("1", "2", "3", "4", "5"):
                db.execute(
                    """INSERT INTO ratings VALUES (?,?,?,?) ON CONFLICT(skin,author)
                    DO UPDATE SET stars=excluded.stars, version=excluded.version""",
                    (skin_id, author, int(value), release),
                )
            elif action == "comment" and 1 <= len(value.strip()) <= 1000:
                db.execute(
                    "INSERT INTO comments(skin,author,text,version,created) VALUES (?,?,?,?,?)",
                    (skin_id, author, value.strip(), release, now()),
                )
            else:
                return 400
            return 200

    def comments(self, skin_id, before):
        with self.db() as db:
            return [
                dict(r)
                for r in db.execute(
                    """SELECT c.id,c.text,c.version,c.created,
                a.name AS author,a.id AS author_id FROM comments c JOIN authors a ON a.id=c.author
                WHERE c.skin=? AND c.id < ? ORDER BY c.id DESC LIMIT 51""",
                    (skin_id, before),
                )
            ]

    def stars(self, skin_id, author):
        with self.db() as db:
            row = db.execute(
                "SELECT stars FROM ratings WHERE skin=? AND author=?", (skin_id, author)
            ).fetchone()
            return row[0] if row else 0
