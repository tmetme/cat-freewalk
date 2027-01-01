# Custom Cursor 创意工坊

[Custom Cursor](https://cc.neko-tail.wang/) 的[创意工坊](https://cc.neko-tail.wang/workshop/)提供[中文](https://cc.neko-tail.wang/workshop/?lang=zh)、[日本語](https://cc.neko-tail.wang/workshop/?lang=ja)、[English](https://cc.neko-tail.wang/workshop/?lang=en) 三种界面。任何人都可以浏览、查看评分和评论、下载 `.ccskin`。图片角色按 `idle` 帧播放，系统要求减少动态效果时显示静帧。三渲二角色下载后由 CC 渲染。

## 登录、评论和发布

1. 点击皮肤卡片进入详情页，选择「登录猫尾」。每个[猫尾账号](https://user.neko-tail.wang/)可给每款皮肤评 1～5 星，重新评分替换前一次。每条评论限 1～1,000 个字符，附发布时页面所示的皮肤版本、署名和 UTC 时间。登录后只能删除自己的评论。
2. 发布前用 `cat-cursor --validate-skin "角色目录"` 检查设计。运行 `cat-cursor --login` 打开浏览器，核对 CC 显示的 8 位码与网页一致，再点击「核对并授权」。只批准自己刚刚发起的登录。设备码 10 分钟后过期，授权完成后返回 CC。
3. 使用 `cat-cursor --publish-skin "角色目录"` 上传。新皮肤的 ID 归首次发布它的猫尾账号所有，只有该账号可发布更新。公开署名由显示名和工坊随机分配的固定编号组成，重名不会混淆作者。改名后重新登录会同步署名。升级前的作品归官方 `Custom Cursor · #cc` 所有，保留历史版本，普通账号不能接管。
4. `cat-cursor --logout` 只清除本机凭据。网页「退出工坊」只注销当前工坊网页会话。桌面端发布授权最长 30 天，在[账户页](https://cc.neko-tail.wang/workshop/account)可随时撤销所有桌面端授权。请勿分享本机的登录凭据文件、设备码或客户端密钥。只想导出文件时用 `--share-skin`，无需登录。

从内网版迁移后请重新登录。CC 通过系统的 HTTPS 信任链访问公网工坊，旧的 `workshop-ca.pem` 不再读取。旧设备凭据不能用于新站。已安装的工坊皮肤只有在作者编号吻合时才能继续自动更新。

## 公网部署

BoardLight 运行独立的 Cloudflare Tunnel。它仅将 `cc.neko-tail.wang` 转给 `127.0.0.1:9463` 上的 Nginx。站点根目录提供静态产品页，Nginx 将 `/workshop/` 及以下请求原样转发给 `127.0.0.1:9462` 的 Python 服务。两端都只监听回环地址。公网访问使用 HTTPS，无需在路由器上开放端口。代理不记录访问日志，也不缓存工坊响应。

### 猫尾账号的 OIDC 配置

先在猫尾账号服务的生产环境登记机密客户端。只允许下表中的精确回调，使用独立生成的密钥。在 BoardLight 服务用户的 `~/.config/cat-cursor-workshop/heron.json` 中保存四个字符串。目录权限为 `0700`，文件权限为 `0600`。不要把客户端密钥、隧道凭据或用户令牌放进仓库、命令参数或日志。

| 字段 | 值 |
| --- | --- |
| `issuer` | `https://user.neko-tail.wang` |
| `client_id` | `cat-cursor-workshop` |
| `client_secret` | 由猫尾账号服务发放，仅保存在工坊服务端 |
| `redirect_uri` | `https://cc.neko-tail.wang/workshop/auth/callback` |

工坊以 `openid profile` 范围使用授权码流程、S256 PKCE 和 `client_secret_basic`。登录状态与浏览器绑定且只能消费一次。工坊从猫尾账号服务的 JWKS 端点获取签名公钥，校验 RS256 签名、签发方、受众、有效期和 nonce，再核对 UserInfo 的 subject。数据库以 `(issuer, subject)` 唯一识别用户，接口只公开显示名和工坊编号。工坊不会将猫尾账号的令牌传给 CC。网页会话期限为 12 小时，使用 Secure、HttpOnly、SameSite=Lax Cookie，路径限制在 `/workshop/`，写操作校验来源和 CSRF 令牌。桌面凭据与网页会话分开，数据库只保存二者的摘要。

### 服务安装与升级

需要 Python 3.12+、SQLite 3.35+、uv、curl、带 HTTP realip 模块的 Nginx、cloudflared 和 systemd 用户服务。升级前使用 SQLite 备份功能保存 `~/.local/share/cat-cursor-workshop/packages.db`，另行保护服务配置与密钥。迁移签发方时应先停止旧工坊，备份并清掉旧的临时授权记录（`logins`、`devices`、`credentials`）。保留原有作者、作品和评价，跨签发方的账号不能按同名合并。

在 BoardLight 以服务用户从仓库根目录运行以下命令。脚本安装私有虚拟环境、主页和反向代理，仅重启 Custom Cursor 的工坊与站点服务。开机运行依赖该用户启用 Linger。

```sh
sh workshop/install-boardlight.sh
systemctl --user is-active cat-cursor-workshop cat-cursor-site
loginctl show-user "$USER" -p Linger
curl -fsS --noproxy '*' http://127.0.0.1:9462/health
```

### 首次连接公网

已完成 DNS 路由的环境只需在更新隧道配置时运行 `sh workshop/install-tunnel.sh`。新环境使用有该域名权限的 cloudflared 管理证书，确保主机名没有指向其他服务的记录。以下命令分别创建专用隧道、验证并启动连接、添加 DNS 路由。凭据保存在服务用户私有目录。

```sh
set -eu
umask 077
cfg="$HOME/.config/cat-cursor-workshop"
cloudflared tunnel create --credentials-file "$cfg/tunnel.json" board-a-cat-cursor
chmod 600 "$cfg/tunnel.json"
sh workshop/install-tunnel.sh
cloudflared tunnel --config "$cfg/tunnel.yml" route dns board-a-cat-cursor cc.neko-tail.wang
curl -fsS https://cc.neko-tail.wang/workshop/health
cat-cursor --workshop
```

需要暂时关闭公网入口时，可使用 `systemctl --user stop cat-cursor-tunnel`，无需改动其他域名。故障排查先检查三个用户服务，再检查 `http://127.0.0.1:20468/ready` 的隧道状态。请勿启用包含 Cookie、授权码或请求头的调试日志。

## 版本与协议

下表路径以 `https://cc.neko-tail.wang/workshop` 为前缀。例如目录地址为 [`/workshop/v1/skins`](https://cc.neko-tail.wang/workshop/v1/skins)。

| 方法 | 路径 | 内容 |
| --- | --- | --- |
| GET | `/health` | 存活探针 |
| GET | `/v1/skins` | `skins` 数组，每个 ID 的最新版本及其 `name`、`mode`、`bytes`、`sha256`、`author`、`author_id`、平均分 `rating`、评分数 `ratings` 和评论数 `comments` |
| GET | `/v1/skins/{id}` | 当前版本的 `.ccskin` 原始包 |
| GET | `/v1/skins/{id}/sprite.png` | 图片角色的完整精灵图 |
| POST | `/v1/device` | 提交空 JSON 对象，获取设备凭证、核对码、验证页面、有效期和轮询间隔 |
| POST | `/v1/device/token` | JSON 提交 `device_code`，按 3 秒间隔轮询。等待返回 202，取消或过期返回 410，批准返回 200 和只能领取一次的桌面发布凭据 |
| PUT | `/v1/skins/{id}` | 使用桌面端的 Bearer 凭据发布，要求 Content-Length，最大 16 MiB |

包为 UTF-8 JSON。顶层仅有 `manifest` 和 `files`。前者对应 [小行星样例的 skin.json](../examples/orbit/skin.json)，后者使用带填充的标准 Base64。图片模式仅允许 `sprite.png` 与 `sprite.json`，三渲二模式仅允许 `model.json`。服务核对清单字段、文件名、PNG 头尾、宽高与帧范围，不解释行为或运行脚本。清单最多 64 KiB，三渲二模型最多 512 KiB，包含 1～64 个部件。图片单边最大 8192 像素，总面积最多 16,777,216 像素。客户端安装前还会做完整的素材解码和设计检查。

ID 由小写英文字母、数字和连字符组成，首字符不能为连字符，最长 63 字符。版本号为不带前导零的三个十进制非负整数，例如 `1.10.0` 高于 `1.9.0`。同一 ID 只接受更高版本。SQLite 事务保证并发发布的顺序。首次发布返回 201，重试当前版本且字节完全相同返回 200，凭据无效返回 401，非作者返回 403，版本倒退或试图改写当前版本返回 409。需要修复已发布皮肤时请递增版本号重新发布。

## 本地回归测试

测试使用随机密钥签发的模拟令牌、临时数据库和回环地址，不连接工坊或真实账号。请从仓库根目录执行。

```sh
uv venv --python 3.14 target/cc-workshop/.venv
uv pip install --python target/cc-workshop/.venv/bin/python -r workshop/requirements.txt
target/cc-workshop/.venv/bin/python -B -m unittest discover -s workshop -v
```
