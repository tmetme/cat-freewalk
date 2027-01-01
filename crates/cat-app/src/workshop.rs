//! Public catalog reads and Heron device authorization for publishing.
//! Never send workshop credentials to the release host or follow redirects
//! with them. Only the short user code may appear in the browser URL.
use crate::skins::{self, LIMIT, Mode, Result, Skin};
use cat_core::i18n::Locale;
use cat_core::{tr, tr_format};
use semver::Version;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    ffi::OsStr,
    fs,
    io::{Read, Seek, Write},
    path::Path,
    process::{Command, Stdio},
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

pub const ABOUT: &str = "https://cc.neko-tail.wang/";
const URL: &str = "https://cc.neko-tail.wang/workshop";
const HERON: &str = "https://user.neko-tail.wang";
const SESSION: &str = "heron-session.json";
const AUTH_LIMIT: usize = 8192;

pub fn web_url(locale: Locale) -> String {
    format!("{URL}/?lang={}", locale.text("zh", "ja", "en"))
}

pub fn login_label(locale: Locale) -> &'static str {
    locale.text("登录猫尾", "猫尾にログイン", "Sign in to Neko Tail")
}

pub fn logout_label(locale: Locale) -> &'static str {
    locale.text(
        "退出猫尾账号",
        "猫尾アカウントからログアウト",
        "Sign out of your Neko Tail account",
    )
}

pub fn verification_message(locale: Locale, code: &str) -> String {
    let label = locale.text("核对码", "確認コード", "Verification code");
    format!("{} · {label} {code}", login_label(locale))
}

pub fn account_message(locale: Locale, name: &str) -> String {
    let account = locale.text("猫尾账号", "猫尾アカウント", "Neko Tail account");
    format!("{account} · {name}")
}

fn sign_in_again() -> &'static str {
    tr!(
        "请重新登录猫尾",
        "猫尾に再度ログインしてください",
        "Sign in to Neko Tail again"
    )
}

fn invalid_request() -> &'static str {
    tr!(
        "猫尾登录验证请求无效",
        "猫尾のログイン確認リクエストが無効です",
        "Invalid Neko Tail verification request"
    )
}

fn invalid_session() -> &'static str {
    tr!(
        "猫尾登录凭据无效",
        "猫尾のログイン情報が無効です",
        "Invalid Neko Tail sign-in credentials"
    )
}

fn invalid_lock() -> &'static str {
    tr!(
        "猫尾登录状态的锁文件无效",
        "猫尾のログイン用ロックファイルが無効です",
        "Invalid Neko Tail session lock file"
    )
}

fn cancelled() -> &'static str {
    tr!(
        "猫尾登录已取消或已过期",
        "猫尾へのログインがキャンセルされたか、期限切れになりました",
        "Neko Tail sign-in cancelled or expired"
    )
}

fn login_failed(status: u16) -> String {
    tr_format!(
        "登录猫尾失败（HTTP {}）",
        "猫尾にログインできませんでした（HTTP {}）",
        "Neko Tail sign-in failed (HTTP {})",
        status
    )
}

#[derive(Debug, Clone, Deserialize)]
pub struct Entry {
    pub id: String,
    pub name: String,
    pub version: Version,
    pub mode: Mode,
    pub sha256: String,
    pub bytes: usize,
    #[serde(default)]
    pub author: String,
    #[serde(default)]
    pub author_id: String,
    #[serde(default)]
    pub rating: f64,
    #[serde(default)]
    pub ratings: u64,
    #[serde(default)]
    pub comments: u64,
}

fn author_id(id: &str) -> bool {
    id == "cc"
        || (id.len() == 12
            && id
                .bytes()
                .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase()))
}

impl Entry {
    fn valid(&self) -> bool {
        skins::valid_id(&self.id)
            && skins::valid_label(&self.name)
            && self.version.pre.is_empty()
            && self.version.build.is_empty()
            && self.bytes <= LIMIT
            && self.sha256.len() == 64
            && self.sha256.bytes().all(|b| b.is_ascii_hexdigit())
            && (self.author.is_empty() || skins::valid_label(&self.author))
            && (self.author_id.is_empty() || author_id(&self.author_id))
            && (0.0..=5.0).contains(&self.rating)
    }

    fn origin(&self) -> String {
        // Versions predating Heron are reserved to CC by the server.
        match self.author_id.as_str() {
            "" | "cc" => URL.to_owned(),
            id => format!("{URL}#{id}"),
        }
    }

    pub fn same_author(&self, installed: &Skin) -> bool {
        same_origin(installed, &self.origin())
    }

    pub fn label(&self) -> String {
        let mut label = format!("{} v{}", self.name, self.version);
        if !self.author.is_empty() {
            label.push_str(" · ");
            label.push_str(&self.author);
        }
        if !self.author_id.is_empty() && self.author_id != "cc" {
            label.push_str(" · #");
            label.push_str(&self.author_id);
        }
        let rating = if self.ratings == 0 {
            "—".to_owned()
        } else {
            format!("{:.1}", self.rating)
        };
        format!(
            "{label} · ★ {rating} ({}) · 💬 {}",
            self.ratings, self.comments
        )
    }
}

/// The original catalog moved with its existing author IDs. Accept an old
/// installation marker for this upgrade only when its owner matches exactly.
/// Never use the marker as a network destination.
pub(crate) fn same_origin(installed: &Skin, expected: &str) -> bool {
    const LAN: &str = "https://10.10.10.99:9462";
    let Ok(bytes) = skins::read_limit(&installed.dir.join(".origin"), 256) else {
        return false;
    };
    if bytes == expected.as_bytes() {
        return true;
    }
    let Some(owner) = expected.strip_prefix(URL) else {
        return false;
    };
    (owner.is_empty() || owner.strip_prefix('#').is_some_and(author_id))
        && bytes.strip_prefix(LAN.as_bytes()) == Some(owner.as_bytes())
}

#[derive(Deserialize)]
struct Catalog {
    skins: Vec<Entry>,
}

pub fn digest(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

enum Request<'a> {
    Release,
    Get,
    Device(&'a [u8]),
    Publish(&'a [u8], &'a Session),
}

fn curl() -> Command {
    #[cfg(target_os = "macos")]
    let mut command = Command::new("/usr/bin/curl");
    #[cfg(target_os = "linux")]
    let mut command = Command::new(if Path::new("/usr/bin/curl").is_file() {
        "/usr/bin/curl"
    } else {
        "curl"
    });
    #[cfg(windows)]
    let mut command = {
        use std::{os::windows::process::CommandExt, path::PathBuf};
        let root = std::env::var_os("SystemRoot").unwrap_or_else(|| r"C:\Windows".into());
        let mut command = Command::new(PathBuf::from(root).join(r"System32\curl.exe"));
        command.creation_flags(0x08000000);
        command
    };
    command.env_remove("SSLKEYLOGFILE");
    command
}

/// Keep device codes and bearer tokens in pipes. Curl writes a three-digit
/// status after the response, including for pending and expired logins.
fn request(url: &str, max: usize, request: Request<'_>) -> Result<(u16, Vec<u8>)> {
    let mut c = curl();
    c.args([
        "-q",
        "--silent",
        "--globoff",
        "--proto",
        "=https",
        "--proto-redir",
        "=https",
        "--connect-timeout",
        "6",
        "--max-time",
        if matches!(request, Request::Device(_)) {
            "15"
        } else {
            "90"
        },
        "--user-agent",
        "Custom-Cursor/CC",
        "--max-filesize",
        &max.to_string(),
        "--write-out",
        "%{http_code}",
        "--url",
        url,
    ])
    .stdin(Stdio::null())
    .stdout(Stdio::piped())
    .stderr(Stdio::null());
    // Use system TLS verification. Only unauthenticated app downloads may
    // follow redirects to a release asset host.
    if matches!(request, Request::Release) {
        c.args(["--location", "--max-redirs", "4"]);
    } else {
        let route = url.strip_prefix(URL).ok_or("Invalid workshop host")?;
        let skin = route
            .strip_prefix("/v1/skins/")
            .is_some_and(skins::valid_id);
        if !match request {
            Request::Get => route == "/v1/skins" || skin,
            Request::Device(_) => matches!(route, "/v1/device" | "/v1/device/token"),
            Request::Publish(..) => skin,
            Request::Release => unreachable!(),
        } {
            return Err("Invalid workshop request".into());
        }
        c.args(["--max-redirs", "0"]);
    }
    let upload;
    let header;
    let input = match request {
        Request::Release | Request::Get => None,
        Request::Device(json) => {
            c.args([
                "--header",
                "Content-Type: application/json",
                "--data-binary",
                "@-",
            ]);
            Some(json)
        }
        Request::Publish(data, s) => {
            upload = tempfile::NamedTempFile::new()?;
            upload.as_file().write_all(data)?;
            c.arg("--upload-file").arg(upload.path()).args([
                "--header",
                "Content-Type: application/json",
                "--header",
                "Expect:",
                "--header",
                "@-",
            ]);
            header = format!("Authorization: Bearer {}\n", s.bearer);
            Some(header.as_bytes())
        }
    };
    if input.is_some() {
        c.stdin(Stdio::piped());
    }
    let mut child = c.spawn()?;
    let mut data = Vec::new();
    let response = (|| -> Result<()> {
        if let Some(input) = input {
            child
                .stdin
                .take()
                .ok_or("No request pipe")?
                .write_all(input)?;
        }
        child
            .stdout
            .take()
            .ok_or("No response pipe")?
            .take(max as u64 + 4)
            .read_to_end(&mut data)?;
        Ok(())
    })();
    if response.is_err() {
        let _ = child.kill();
    }
    let status = child.wait()?;
    response?;
    if !status.success() || data.len() < 3 || data.len() > max + 3 {
        return Err("CC HTTPS request failed or exceeded size limit".into());
    }
    let end = data.len() - 3;
    let code = std::str::from_utf8(&data[end..])?.parse::<u16>()?;
    data.truncate(end);
    Ok((code, data))
}

fn success((status, data): (u16, Vec<u8>)) -> Result<Vec<u8>> {
    match status {
        200..=299 => Ok(data),
        401 => Err(sign_in_again().into()),
        _ => Err(format!("CC HTTP {status}").into()),
    }
}

pub fn release(url: &str, max: usize) -> Result<Vec<u8>> {
    success(request(url, max, Request::Release)?)
}

pub fn catalog() -> Result<Vec<Entry>> {
    let data = success(request(
        &format!("{URL}/v1/skins"),
        1024 * 1024,
        Request::Get,
    )?)?;
    let catalog: Catalog = serde_json::from_slice(&data)?;
    if !catalog.skins.iter().all(Entry::valid) {
        return Err("Invalid CC workshop catalog".into());
    }
    Ok(catalog.skins)
}

fn token_valid(token: &str) -> bool {
    token.len() == 43
        && token
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
}

#[derive(Deserialize)]
struct Device {
    user_code: String,
    device_code: String,
    verification_uri: String,
    verification_uri_complete: String,
    expires_in: u64,
    interval: u64,
}

impl Device {
    fn validate(&self) -> Result<()> {
        if self.user_code.len() != 8
            || !self
                .user_code
                .bytes()
                .all(|b| b.is_ascii_uppercase() || matches!(b, b'2'..=b'9'))
            || !token_valid(&self.device_code)
            || self.verification_uri != format!("{URL}/device")
            || self.verification_uri_complete != format!("{URL}/device?code={}", self.user_code)
            || !(1..=600).contains(&self.expires_in)
            || !(1..=self.expires_in).contains(&self.interval)
        {
            return Err(invalid_request().into());
        }
        Ok(())
    }
}

#[derive(Serialize, Deserialize)]
struct Session {
    workshop: String,
    issuer: String,
    // The old LAN client expects "access_token". Keep these files mutually
    // incompatible so even a downgrade cannot send a token across services.
    bearer: String,
    name: String,
    author_id: String,
    expires_at: u64,
}

fn now() -> Result<u64> {
    Ok(SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs())
}

impl Session {
    fn label(&self) -> String {
        format!("{} · #{}", self.name, self.author_id)
    }

    fn valid(&self) -> bool {
        self.workshop == URL
            && self.issuer == HERON
            && token_valid(&self.bearer)
            && skins::valid_label(&self.name)
            && author_id(&self.author_id)
    }
}

fn session(home: &Path) -> Result<Session> {
    let path = home.join(SESSION);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if path.symlink_metadata()?.permissions().mode() & 0o077 != 0 {
            return Err(tr!(
                "猫尾登录凭据的文件权限不安全",
                "猫尾のログイン情報のファイル権限が安全ではありません",
                "Insecure file permissions for Neko Tail sign-in credentials"
            )
            .into());
        }
    }
    let s: Session = serde_json::from_slice(&skins::read_limit(&path, AUTH_LIMIT)?)
        .map_err(|_| invalid_session())?;
    if !s.valid() || s.expires_at <= now()? {
        return Err(sign_in_again().into());
    }
    Ok(s)
}

fn store(home: &Path, s: &Session) -> Result<()> {
    // write_atomic uses a private NamedTempFile (0600 on Unix), sync, then rename.
    skins::write_atomic(&home.join(SESSION), &serde_json::to_vec(s)?)
}

/// Serialize local credential changes across the tray and CLI. A logout
/// or another login invalidates any outstanding browser confirmation.
/// The file contains only a counter, never a device code or a token.
fn lock_session(home: &Path, advance: bool) -> Result<(fs::File, u64)> {
    fs::create_dir_all(home)?;
    let path = home.join(".heron-generation");
    let mut file = fs::File::options()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(&path)?;
    if !path.symlink_metadata()?.is_file() {
        return Err(invalid_lock().into());
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if file.metadata()?.nlink() != 1 {
            return Err(invalid_lock().into());
        }
    }
    file.lock()?;
    let mut bytes = [0; 8];
    if file.metadata()?.len() == 8 {
        file.read_exact(&mut bytes)?;
    }
    let mut generation = u64::from_le_bytes(bytes);
    if advance {
        generation = generation.wrapping_add(1);
        file.rewind()?;
        file.write_all(&generation.to_le_bytes())?;
        file.set_len(8)?;
    }
    Ok((file, generation))
}

fn poll(status: u16, data: &[u8]) -> Result<Option<Session>> {
    #[derive(Deserialize)]
    struct Pending {
        pending: bool,
    }
    #[derive(Deserialize)]
    struct Token {
        access_token: String,
        token_type: String,
        expires_in: u64,
        name: String,
        author_id: String,
    }
    match status {
        202 if serde_json::from_slice::<Pending>(data).is_ok_and(|p| p.pending) => Ok(None),
        410 => Err(cancelled().into()),
        200 => {
            let token: Token = serde_json::from_slice(data).map_err(|_| {
                tr!(
                    "猫尾登录响应无效",
                    "猫尾のログイン応答が無効です",
                    "Invalid Neko Tail sign-in response"
                )
            })?;
            if token.token_type != "Bearer" || !(1..=2592000).contains(&token.expires_in) {
                return Err(invalid_session().into());
            }
            let s = Session {
                workshop: URL.into(),
                issuer: HERON.into(),
                bearer: token.access_token,
                name: token.name,
                author_id: token.author_id,
                expires_at: now()? + token.expires_in,
            };
            if !s.valid() {
                return Err(invalid_session().into());
            }
            Ok(Some(s))
        }
        _ => Err(login_failed(status).into()),
    }
}

pub fn login(home: &Path, show: impl FnOnce(&str)) -> Result<String> {
    login_with(
        home,
        |url, body| request(url, AUTH_LIMIT, Request::Device(body)),
        |code, url| {
            show(code);
            crate::desktop::open(OsStr::new(url))
        },
        thread::sleep,
    )
}

fn login_with(
    home: &Path,
    mut post: impl FnMut(&str, &[u8]) -> Result<(u16, Vec<u8>)>,
    verify: impl FnOnce(&str, &str) -> Result<()>,
    mut wait: impl FnMut(Duration),
) -> Result<String> {
    let generation = lock_session(home, true)?.1;
    let start = Instant::now();
    let (status, data) = post(&format!("{URL}/v1/device"), b"{}")?;
    if status != 200 {
        return Err(login_failed(status).into());
    }
    let d: Device = serde_json::from_slice(&data).map_err(|_| invalid_request())?;
    d.validate()?;
    let expires = Duration::from_secs(d.expires_in);
    let interval = Duration::from_secs(d.interval);
    let active = || -> Result<fs::File> {
        let (lock, current) = lock_session(home, false)?;
        if current != generation || start.elapsed() >= expires {
            return Err(cancelled().into());
        }
        Ok(lock)
    };
    drop(active()?);
    verify(&d.user_code, &d.verification_uri_complete)?;
    let body = serde_json::to_vec(&serde_json::json!({"device_code":d.device_code}))?;
    loop {
        wait(interval.min(expires.saturating_sub(start.elapsed())));
        drop(active()?);
        let (status, data) = post(&format!("{URL}/v1/device/token"), &body)?;
        if let Some(s) = poll(status, &data)? {
            let _lock = active()?;
            store(home, &s)?;
            return Ok(s.label());
        }
    }
}

pub fn username(home: &Path) -> Option<String> {
    session(home).ok().map(|s| s.label())
}

pub fn logout(home: &Path) -> Result<()> {
    let (_lock, _) = lock_session(home, true)?;
    remove_session(home)
}

fn remove_session(home: &Path) -> Result<()> {
    match fs::remove_file(home.join(SESSION)) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e.into()),
    }
}

fn verify(e: &Entry, body: &[u8]) -> Result<()> {
    if body.len() != e.bytes || digest(body) != e.sha256 {
        return Err("Package checksum or length mismatch".into());
    }
    #[derive(Deserialize)]
    struct Header {
        manifest: skins::Manifest,
    }
    let m = serde_json::from_slice::<Header>(body)?.manifest;
    if (m.id, m.name, m.version, m.mode)
        != (e.id.clone(), e.name.clone(), e.version.clone(), e.mode)
    {
        return Err("Unexpected skin manifest".into());
    }
    Ok(())
}

pub fn get(home: &Path, e: &Entry) -> Result<Skin> {
    if !skins::valid_id(&e.id) {
        return Err("Invalid skin ID".into());
    }
    let body = success(request(
        &format!("{URL}/v1/skins/{}", e.id),
        LIMIT,
        Request::Get,
    )?)?;
    verify(e, &body)?;
    skins::install(home, &body, Some(&e.origin()))
}

pub fn update(home: &Path) -> Result<usize> {
    let installed = skins::list(home);
    let mut count = 0;
    for e in catalog()? {
        if let Some(s) = installed.get(&e.id)
            && e.version > s.meta.version
            && e.same_author(s)
        {
            get(home, &e)?;
            count += 1;
        }
    }
    Ok(count)
}

pub fn publish(home: &Path, skin: &Skin, displayed_author: Option<&str>) -> Result<()> {
    let s = session(home).map_err(|_| {
        tr!(
            "请先登录猫尾再发布皮肤",
            "スキンを公開するには猫尾にログインしてください",
            "Sign in to Neko Tail to publish skins"
        )
    })?;
    // The CLI may have changed the active account since the menu opened.
    if displayed_author.is_some_and(|label| label != s.label()) {
        return Err(tr!(
            "猫尾账号已切换，请在发布前确认作者。",
            "猫尾アカウントが変更されました。公開前に作者を確認してください。",
            "Neko Tail account changed. Check the author before publishing."
        )
        .into());
    }
    let body = skin.pack()?;
    let response = request(
        &format!("{URL}/v1/skins/{}", skin.meta.id),
        65536,
        Request::Publish(&body, &s),
    )?;
    if response.0 == 401 {
        let (_lock, _) = lock_session(home, false)?;
        if session(home).is_ok_and(|current| current.bearer == s.bearer) {
            remove_session(home)?;
        }
    }
    success(response)?;
    let entry = catalog()?
        .into_iter()
        .find(|item| item.id == skin.meta.id)
        .ok_or("Not in workshop catalog")?;
    verify(&entry, &body)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn catalog_integrity_is_checked_before_installation() {
        let data=br#"{"manifest":{"schema":1,"name":"Star","mode":"sprite","version":"2.0.0","id":"star"}}"#;
        let mut e = Entry {
            id: "star".into(),
            name: "Star".into(),
            version: Version::new(2, 0, 0),
            mode: Mode::Sprite,
            bytes: data.len(),
            sha256: digest(data),
            author: String::new(),
            author_id: String::new(),
            rating: 0.,
            ratings: 0,
            comments: 0,
        };
        verify(&e, data).unwrap();
        assert!(verify(&e, b"{}").is_err());
        e.id = "wrong".into();
        assert!(verify(&e, data).is_err());
    }
    fn device(code: &str) -> Device {
        Device {
            user_code: code.into(),
            device_code: "d".repeat(43),
            verification_uri: format!("{URL}/device"),
            verification_uri_complete: format!("{URL}/device?code={code}"),
            expires_in: 600,
            interval: 3,
        }
    }

    fn response() -> Vec<u8> {
        serde_json::to_vec(&json!({
            "token_type":"Bearer","expires_in":2592000,"access_token":"w".repeat(43),
            "author_id":"abc123de4567","name":"小花"
        }))
        .unwrap()
    }

    fn challenge() -> Vec<u8> {
        serde_json::to_vec(&json!({
            "device_code":"d".repeat(43),
            "user_code":"ABC2EFGH",
            "verification_uri":"https://cc.neko-tail.wang/workshop/device",
            "verification_uri_complete":"https://cc.neko-tail.wang/workshop/device?code=ABC2EFGH",
            "expires_in":600,"interval":3,
        }))
        .unwrap()
    }

    #[test]
    fn cannot_send_device_data_to_other_routes_hosts_or_redirects() {
        for url in [
            format!("{URL}/v1/skins"),
            format!("{URL}@example.org/v1/device"),
            format!("{URL}/v1/device?redirect=test"),
            format!("{URL}/v1/device/../skins"),
            "https://cc.neko-tail.wang/v1/device".into(),
            "https://cc.neko-tail.wang/workshop2/v1/device".into(),
            "https://user.neko-tail.wang/workshop/v1/device".into(),
        ] {
            let err = request(&url, AUTH_LIMIT, Request::Device(b"{}")).unwrap_err();
            assert!(err.to_string().starts_with("Invalid workshop"));
        }
        assert!(success((307, challenge())).is_err());
    }

    #[test]
    fn tray_opens_the_product_root_and_the_localized_public_workshop() {
        for (locale, language) in [(Locale::Zh, "zh"), (Locale::Ja, "ja"), (Locale::En, "en")] {
            assert_eq!(
                web_url(locale),
                format!("https://cc.neko-tail.wang/workshop/?lang={language}")
            );
        }
        assert_eq!(ABOUT, "https://cc.neko-tail.wang/");
    }

    #[test]
    fn logout_during_approval_cannot_resurrect_a_session() {
        let tmp = tempfile::tempdir().unwrap();
        let home = tmp.path();
        let result = login_with(
            home,
            |url, _| {
                if url == format!("{URL}/v1/device") {
                    return Ok((200, challenge()));
                }
                logout(home)?;
                Ok((200, response()))
            },
            |_, _| Ok(()),
            |_| {},
        );
        assert!(result.is_err());
        assert!(username(home).is_none());
    }

    #[test]
    fn opens_only_matching_workshop_device_links() {
        let mut d = device("ABCDEFG2");
        d.validate().unwrap();
        d.verification_uri_complete.push_str("&redirect=other");
        assert!(d.validate().is_err());
        d.verification_uri_complete = format!("{URL}/device?code=ABCDEFG3");
        assert!(d.validate().is_err());
        d.verification_uri_complete = "https://example.org/device?code=ABCDEFG2".into();
        assert!(d.validate().is_err());
        d.verification_uri = "https://cc.neko-tail.wang/device".into();
        d.verification_uri_complete = "https://cc.neko-tail.wang/device?code=ABCDEFG2".into();
        assert!(d.validate().is_err());
        assert!(device("AAAAAAA/").validate().is_err());
        assert!(device("ABC2").validate().is_err());
    }

    #[test]
    fn authentication_errors_name_the_account_service_without_internal_labels() {
        for err in [
            success((401, vec![])).err().unwrap(),
            poll(410, b"").err().unwrap(),
            poll(503, b"").err().unwrap(),
            poll(200, br#"{"error":"internal"}"#).err().unwrap(),
            device("bad").validate().unwrap_err(),
        ] {
            let text = err.to_string();
            assert!(
                text.contains("猫尾") || text.contains("Neko Tail"),
                "{text}"
            );
            assert!(!text.to_lowercase().contains("heron"), "{text}");
        }
    }

    #[test]
    fn pending_and_cancelled_do_not_grant_access() {
        assert!(poll(202, br#"{"pending":true}"#).unwrap().is_none());
        assert!(poll(202, br#"{"pending":false}"#).is_err());
        assert!(poll(410, &response()).is_err());
        assert!(poll(302, &response()).is_err());
        assert!(poll(200, br#"{"access_token":"bad"}"#).is_err());
        let malformed = br#"{"expires_in":"private value"}"#;
        let error = poll(200, malformed).err().unwrap();
        assert!(!error.to_string().contains("private value"));
    }

    #[test]
    fn device_login_waits_for_confirmation_then_saves_the_new_session() {
        let tmp = tempfile::tempdir().unwrap();
        let home = tmp.path();
        let mut polls = 0;
        let mut waited = Duration::ZERO;
        let user = login_with(
            home,
            |url, data| {
                assert!(username(home).is_none());
                if url == "https://cc.neko-tail.wang/workshop/v1/device" {
                    assert_eq!(data, b"{}");
                    return Ok((200, challenge()));
                }
                assert_eq!(url, "https://cc.neko-tail.wang/workshop/v1/device/token");
                assert!(
                    serde_json::from_slice::<serde_json::Value>(data)?
                        == json!({"device_code":"d".repeat(43)})
                );
                polls += 1;
                if polls == 1 {
                    Ok((202, br#"{"pending":true}"#.to_vec()))
                } else {
                    Ok((200, response()))
                }
            },
            |code, url| {
                assert_eq!(code, "ABC2EFGH");
                assert_eq!(
                    url,
                    "https://cc.neko-tail.wang/workshop/device?code=ABC2EFGH"
                );
                Ok(())
            },
            |interval| waited += interval,
        )
        .unwrap();
        assert_eq!(waited, Duration::from_secs(6));
        assert_eq!(polls, 2);
        assert_eq!(user, "小花 · #abc123de4567");
        assert_eq!(username(home), Some(user));
        assert!(session(home).unwrap().bearer == "w".repeat(43));
    }

    #[test]
    fn old_or_mismatched_heron_credentials_cannot_authorize_public_uploads() {
        let tmp = tempfile::tempdir().unwrap();
        let home = tmp.path();
        let path = home.join("heron-session.json");
        let old = json!({
            "access_token":"a".repeat(43), "name":"Artist", "author_id":"123456789abc",
            "expires_at":now().unwrap() + 60
        });
        skins::write_atomic(&path, &serde_json::to_vec(&old).unwrap()).unwrap();
        assert!(username(home).is_none());
        for (field, value) in [
            ("issuer", "https://other.example"),
            ("workshop", "https://cc.neko-tail.wang/another-workshop"),
        ] {
            store(home, &poll(200, &response()).unwrap().unwrap()).unwrap();
            let mut saved: serde_json::Value =
                serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
            // Older builds look for access_token at the top level and must
            // never be able to read a newly issued production credential.
            assert!(saved.get("access_token").is_none());
            saved[field] = value.into();
            skins::write_atomic(&path, &serde_json::to_vec(&saved).unwrap()).unwrap();
            assert!(session(home).is_err());
        }
    }

    #[test]
    fn only_the_same_author_can_upgrade_an_install_from_the_lan_catalog() {
        let mut skin =
            Skin::read(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/galleon-cel"))
                .unwrap();
        let mut entry: Entry = serde_json::from_value(json!({
            "id":skin.meta.id, "name":skin.meta.name, "mode":"cel", "version":"2.0.0",
            "bytes":100, "sha256":digest(b""), "author":"Artist"
        }))
        .unwrap();
        for (suffix, author) in [("", "cc"), ("#123456789abc", "123456789abc")] {
            let tmp = tempfile::tempdir().unwrap();
            let home = tmp.path();
            let original = format!("https://10.10.10.99:9462{suffix}");
            let installed = skins::install(home, &skin.pack().unwrap(), Some(&original)).unwrap();
            skin.meta.version.patch += 1;
            let update = skin.pack().unwrap();
            entry.author_id = "fedcba987654".into();
            assert!(!entry.same_author(&installed));
            assert!(skins::install(home, &update, Some(&entry.origin())).is_err());
            entry.author_id = author.into();
            assert!(entry.same_author(&installed));
            let current = skins::install(home, &update, Some(&entry.origin())).unwrap();
            assert_eq!(
                fs::read_to_string(current.dir.join(".origin")).unwrap(),
                format!("https://cc.neko-tail.wang/workshop{suffix}")
            );
        }
    }

    #[test]
    fn changed_account_cannot_publish_under_another_displayed_identity() {
        let tmp = tempfile::tempdir().unwrap();
        let home = tmp.path();
        store(home, &poll(200, &response()).unwrap().unwrap()).unwrap();
        let skin =
            Skin::read(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/galleon-cel"))
                .unwrap();
        let err = publish(home, &skin, Some("小花 · #fff123de4567")).unwrap_err();
        let message = err.to_string();
        assert!(
            [
                "猫尾账号已切换",
                "猫尾アカウントが変更",
                "Neko Tail account changed"
            ]
            .iter()
            .any(|label| message.contains(label)),
            "{message}"
        );
    }

    #[test]
    fn session_is_private_expires_and_ignores_legacy_token() {
        let tmp = tempfile::tempdir().unwrap();
        let home = tmp.path();
        fs::write(home.join("workshop-token"), "x".repeat(43)).unwrap();
        assert!(session(home).is_err());
        let mut s = poll(200, &response()).unwrap().unwrap();
        store(home, &s).unwrap();
        assert_eq!(username(home).as_deref(), Some("小花 · #abc123de4567"));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let path = home.join(SESSION);
            assert_eq!(
                fs::metadata(&path).unwrap().permissions().mode() & 0o777,
                0o600
            );
            fs::set_permissions(path, fs::Permissions::from_mode(0o644)).unwrap();
            assert!(session(home).is_err());
        }
        s.expires_at = 1;
        store(home, &s).unwrap();
        assert!(username(home).is_none());
        assert!(session(home).is_err());
        logout(home).unwrap();
        logout(home).unwrap();
        assert!(!home.join(SESSION).exists());
    }

    #[test]
    fn installed_workshop_skin_stays_bound_to_its_original_author() {
        let mut entry: Entry = serde_json::from_value(json!({
            "id":"star", "name":"Star", "version":"1.0.0", "mode":"sprite",
            "bytes":100, "sha256":digest(b""), "author":"Artist", "author_id":"123456789abc"
        }))
        .unwrap();
        let origin = entry.origin();
        entry.author = "Renamed".into();
        assert_eq!(entry.origin(), origin);
        entry.author_id = "123456789def".into();
        assert_ne!(entry.origin(), origin);
        entry.author_id = "cc".into();
        assert_eq!(entry.origin(), URL);
    }

    #[test]
    fn labels_include_social_data_without_breaking_old_catalogs() {
        let mut json = json!({"id":"star","name":"Star","version":"2.0.0","mode":"sprite","bytes":127,"sha256":digest(b"")});
        let mut entry = serde_json::from_value::<Entry>(json.clone()).unwrap();
        assert!(entry.valid());
        assert!(entry.label().contains("2.0.0"));
        json["author"] = json!("小花");
        json["author_id"] = json!("abcdef123456");
        json["rating"] = json!(4.25);
        json["ratings"] = json!(11);
        json["comments"] = json!(17);
        entry = serde_json::from_value(json).unwrap();
        assert!(entry.valid());
        for s in ["小花", "#abcdef123456", "4.", "11", "17"] {
            assert!(entry.label().contains(s));
        }
        entry.author_id = "cc".into();
        assert!(!entry.label().contains("#cc"));
        entry.author.push('\n');
        assert!(!entry.valid());
    }
}
