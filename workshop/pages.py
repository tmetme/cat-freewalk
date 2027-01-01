"""Script-free Workshop pages. Only escaped labels and fixed form paths enter markup."""

import html
import json
from datetime import UTC, datetime
from pathlib import Path
from string import Template
from urllib.parse import quote

from auth import MOUNT

TEMPLATE = Template(Path(__file__).with_name("index.html").read_text(encoding="utf-8"))
esc = html.escape


def login_url(path):
    return MOUNT + "/auth/login?next=" + quote(MOUNT + path, safe="")


class Page:
    def __init__(self, lang, user):
        self.lang = lang
        self.user = user

    def t(self, zh, ja, en):
        return {"zh": zh, "ja": ja, "en": en}[self.lang]

    def sign_in_label(self):
        return self.t("登录猫尾", "猫尾にログイン", "Sign in to Neko Tail")

    def layout(self, title, caption, content, path="/"):
        if self.user:
            sign = f'<a href="{MOUNT}/account">{esc(self.user["name"])} · #{self.user["id"]}</a>'
        else:
            sign = f'<a href="{login_url(path)}">{self.sign_in_label()}</a>'
        language = MOUNT + esc(path) + ("&amp;" if "?" in path else "?") + "lang="
        return TEMPLATE.substitute(
            mount=MOUNT,
            product=self.t("/", "/ja.html", "/en.html"),
            workshop=self.t("创意工坊", "ワークショップ", "Workshop"),
            lang=self.lang,
            title=esc(title),
            caption=esc(caption),
            content=content,
            language=language,
            sign=sign,
        ).encode()

    def form(self, path, body):
        return (
            f'<form method="post" action="{MOUNT}{path}">'
            f'<input type="hidden" name="csrf" value="{self.user["csrf"]}">{body}</form>'
        )

    def card(self, item):
        skin_id = item["id"]
        url = f"{MOUNT}/v1/skins/{skin_id}"
        detail = f"{MOUNT}/skins/{skin_id}"
        frame = '<strong class="model">3D</strong>'
        preview = json.loads(item["preview"])
        if preview:
            w, _h, fw, fh, col, row, n, fps = preview
            ratio = 132 / max(fw, fh)
            frame = f"""<span class="crop" style="width:{fw * ratio}px;height:{fh * ratio}px">
              <img loading="lazy" alt="" src="{url}/sprite.png?v={item["version"]}"
                style="width:{w * ratio}px;left:{-fw * col * ratio}px;top:{-fh * row * ratio}px;
                  --offset:{-fw * n * ratio}px;animation:idle {n / max(0.1, min(60, fps))}s steps({n}) infinite">
              </span>"""
        mode = (
            self.t("图片动画", "スプライト", "Sprite")
            if preview
            else self.t("三渲二", "トゥーン", "Cel shaded")
        )
        score = (
            f"★ {item['rating']:.1f} ({item['ratings']})"
            if item["ratings"]
            else self.t("暂无评分", "未評価", "No ratings")
        )
        discussion = self.t("评分与评论", "評価とコメント", "Reviews")
        download = self.t("下载", "ダウンロード", "Download")
        return f"""<article><a href="{detail}"><figure>{frame}</figure></a>
          <div class="meta"><span>{mode}</span> · v{item["version"]} · {skin_id}</div>
          <h2><a href="{detail}">{esc(item["name"])}</a></h2>
          <div class="by">{esc(item["author"])} · #{item["author_id"]}</div>
          <a class="discussion" href="{detail}">{score} · {discussion} ({item["comments"]})</a>
          <a class="download" href="{url}" download>{download} <small>{item["bytes"] / 1024:.0f} KiB ↓</small></a>
          </article>"""

    def home(self, items):
        t = self.t
        cards = "".join(self.card(item) for item in items) or t(
            "还没有皮肤", "スキンはまだありません", "No skins yet"
        )
        return self.layout(
            t("创意工坊", "ワークショップ", "Workshop"),
            t(
                "用 CC 导入皮肤包。登录猫尾后可以评分、评论或授权发布。",
                "スキンは CC に読み込めます。猫尾にログインすると、評価やコメントの投稿、公開の許可ができます。",
                "Import skins in CC. Sign in to Neko Tail to rate, comment or authorize publishing.",
            ),
            f"<section>{cards}</section>",
        )

    def account(self, done):
        t = self.t
        title = t("我的账户", "アカウント", "Account")
        if not self.user:
            return self.layout(
                title,
                "",
                f'<a href="{login_url("/account")}">{self.sign_in_label()} ↗</a>',
                "/account",
            )
        result = {
            "revoked": t(
                "已撤销全部桌面端授权。",
                "デスクトップの連携をすべて解除しました。",
                "All desktop access revoked.",
            ),
            "allowed": t(
                "桌面端已获授权，请返回 CC。",
                "連携を許可しました。CC に戻ってください。",
                "Authorized. Return to CC.",
            ),
            "cancelled": t(
                "已取消授权。", "連携をキャンセルしました。", "Authorization cancelled."
            ),
            "expired": t(
                "设备码已失效，请在 CC 中重试。",
                "コードが無効です。CC から再試行してください。",
                "Invalid code. Try again in CC.",
            ),
        }.get(done, "")
        content = f"<article><h2>{esc(self.user['name'])} · #{self.user['id']}</h2>"
        content += (
            "<p>"
            + t(
                "桌面端发布权限有效期为 30 天。退出工坊后已授权的桌面端仍可发布。",
                "公開の許可は 30 日間有効です。ログアウト後も連携は維持されます。",
                "Desktop publishing access lasts 30 days and remains active after signing out.",
            )
            + "</p>"
        )
        content += f'<a href="{MOUNT}/device">{t("连接桌面端", "デスクトップと連携", "Connect CC")} ↗</a>'
        content += self.form(
            "/revoke",
            f"<button>{t('撤销所有桌面端授权', 'すべての連携を解除', 'Revoke all desktop access')}</button>",
        )
        content += self.form(
            "/logout",
            f'<button class="quiet">{t("退出工坊", "ログアウト", "Sign out of Workshop")}</button>',
        )
        return self.layout(title, result, content + "</article>", "/account")

    def device(self, code):
        t = self.t
        path = "/device" + ("?code=" + code if code else "")
        title = t(
            "授权 CC 发布皮肤", "CC にスキン公開を許可", "Authorize desktop publishing"
        )
        caption = t(
            "只批准你本人刚刚发起的连接。请与 CC 显示的 8 位码核对，切勿批准他人发送的链接。",
            "自分が開始した操作のみ許可してください。CC の 8 桁のコードを照合し、他人からのリンクは承認しないでください。",
            "Approve only your own request. Match the 8 characters in CC. Never approve a link someone sent you.",
        )
        if not self.user:
            body = f'<a class="download" href="{login_url(path)}">{self.sign_in_label()} ↗</a>'
        else:
            desc = t(
                "接下来 30 天，该设备能用你的作者身份上传和更新皮肤。",
                "この端末は 30 日間、あなたの名前でスキンを公開、更新できます。",
                "This device can publish and update your skins for 30 days.",
            )
            body = self.form(
                "/device",
                f"""<label>{t("设备码", "デバイスコード", "Device code")}
              <input name="code" value="{code}" required minlength="8" maxlength="8" autocomplete="off"></label>
              <p>{desc}</p>
              <button class="quiet" name="action" value="cancel">{t("取消", "キャンセル", "Cancel")}</button>
              <button name="action" value="allow">{t("核对并授权", "確認して許可", "Confirm and authorize")}</button>""",
            )
        return self.layout(title, caption, "<article>" + body + "</article>", path)

    def detail(self, item, comments, stars):
        t = self.t
        path = "/skins/" + item["id"]
        release = f'<input type="hidden" name="version" value="{item["version"]}">'
        body = '<div class="detail">' + self.card(item) + '<article class="reviews">'
        if self.user:
            radios = "".join(
                f'<label><input type="radio" name="value" value="{n}" required {"checked" if n == stars else ""}>{n} ★</label>'
                for n in range(1, 6)
            )
            body += self.form(
                path + "/rate",
                release
                + f"""<fieldset><legend>{t("我的评分", "自分の評価", "My rating")}</legend>
                {radios}</fieldset><button>{t("保存评分", "評価を保存", "Save rating")}</button>""",
            )
            body += self.form(
                path + "/comment",
                release
                + f"""<label>{t("评论", "コメント", "Comment")} · v{item["version"]}
              <textarea required name="value" rows="3" maxlength="1000"></textarea></label>
              <button>{t("发表评论", "投稿", "Post comment")}</button>""",
            )
        else:
            body += f'<a href="{login_url(path)}">{t("登录猫尾后评分或评论", "猫尾にログインして評価・コメント", "Sign in to Neko Tail to rate or comment")} ↗</a>'
        for entry in comments[:50]:
            created = datetime.fromtimestamp(entry["created"], UTC).strftime(
                "%Y-%m-%d %H:%M UTC"
            )
            body += f"""<div class="comment"><b>{esc(entry["author"])} · #{entry["author_id"]}</b>
                <div class="meta">v{entry["version"]} · {created}</div><p>{esc(entry["text"])}</p>"""
            if self.user and self.user["id"] == entry["author_id"]:
                body += self.form(
                    path + "/delete",
                    f'<button class="quiet" name="value" value="{entry["id"]}">{t("删除", "削除", "Delete")}</button>',
                )
            body += "</div>"
        if len(comments) > 50:
            body += f'<a href="{MOUNT}{path}?before={comments[49]["id"]}">{t("更早评论", "以前のコメント", "Older comments")} →</a>'
        return self.layout(
            item["name"],
            t("评分与评论", "評価とコメント", "Ratings and comments"),
            body + "</article></div>",
            path,
        )
