//! CC skin format. An installed version is immutable. Activation happens
//! only after all fixed assets can be decoded by the production renderer.
use crate::config::{AppConfig, DotConfig};
use base64::{Engine, engine::general_purpose::STANDARD};
use cat_core::{CatWorld, GlobalInput, MouseButton, MovementProfile};
use cat_render::{CelModel, SkinAtlas, SkinSource};
use semver::Version;
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    fs,
    io::{Read, Write},
    path::{Path, PathBuf},
};

pub type Result<T> = std::result::Result<T, Box<dyn std::error::Error + Send + Sync>>;
pub const LIMIT: usize = 16 * 1024 * 1024;

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Mode {
    Sprite,
    Cel,
}
impl Mode {
    fn assets(self) -> &'static [&'static str] {
        match self {
            Self::Sprite => &["sprite.json", "sprite.png"],
            Self::Cel => &["model.json"],
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Action {
    ClickLeft,
    ClickRight,
    ClickMiddle,
    DoubleClick,
    ScrollUp,
    ScrollDown,
    Meow,
    Loading,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(untagged, deny_unknown_fields)]
pub enum Preview {
    Clip {
        name: String,
        clip: String,
        seconds: f32,
    },
    Event {
        name: String,
        event: Action,
    },
}

impl Preview {
    pub fn name(&self) -> &str {
        match self {
            Self::Clip { name, .. } | Self::Event { name, .. } => name,
        }
    }
    pub fn show(&self, world: &mut CatWorld) {
        use Action::*;
        match self {
            Self::Clip { clip, seconds, .. } => {
                let _ = world.preview_clip(clip, *seconds);
            }
            Self::Event { event, .. } => match event {
                Meow => world.push_input(GlobalInput::Meow),
                Loading => world.push_input(GlobalInput::Loading(true)),
                ScrollUp | ScrollDown => world.push_input(GlobalInput::Scroll {
                    delta_x: 0.,
                    delta_y: if matches!(event, ScrollUp) { 50. } else { -50. },
                }),
                _ => {
                    let button = match event {
                        ClickRight => MouseButton::Right,
                        ClickMiddle => MouseButton::Middle,
                        _ => MouseButton::Left,
                    };
                    for _ in 0..if matches!(event, DoubleClick) { 2 } else { 1 } {
                        world.push_input(GlobalInput::MouseDown(button));
                        world.push_input(GlobalInput::MouseUp(button));
                    }
                }
            },
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Manifest {
    pub schema: u32,
    pub id: String,
    pub name: String,
    pub version: Version,
    pub mode: Mode,
    #[serde(default)]
    pub movement: MovementProfile,
    #[serde(default = "unit")]
    pub scale: f32,
    #[serde(default)]
    pub anchor: [f32; 2],
    #[serde(default)]
    pub dot: DotConfig,
    #[serde(default)]
    pub previews: Vec<Preview>,
}

fn unit() -> f32 {
    1.
}
pub fn valid_id(id: &str) -> bool {
    (1..=63).contains(&id.len())
        && !id.starts_with('-')
        && id
            .bytes()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'-')
}
pub fn valid_label(text: &str) -> bool {
    !text.trim().is_empty() && text.chars().count() <= 64 && !text.chars().any(char::is_control)
}
impl Manifest {
    fn validate(&self) -> std::result::Result<(), String> {
        if self.schema != 1
            || !valid_id(&self.id)
            || !valid_label(&self.name)
            || !self.version.pre.is_empty()
            || !self.version.build.is_empty()
        {
            return Err("Expected skin schema 1, id, name and a three-part release version".into());
        }
        self.movement.validate()?;
        if !(0.35..=3.).contains(&self.scale)
            || self.anchor.iter().any(|v| !(-512.0..=512.).contains(v))
            || !(1.0..=32.).contains(&self.dot.radius)
            || !(0.0..=8.).contains(&self.dot.stroke_width)
            || self
                .dot
                .fill_rgba
                .iter()
                .chain(&self.dot.stroke_rgba)
                .any(|v| !(0.0..=1.).contains(v))
        {
            return Err("Invalid skin scale, anchor or pointer dot".into());
        }
        if self.previews.len() > 24
            || self.previews.iter().any(|p| {
                !valid_label(p.name())
                    || match p {
                        Preview::Clip { clip, seconds, .. } => {
                            clip.len() > 64 || !valid_label(clip) || !(0.01..=60.).contains(seconds)
                        }
                        Preview::Event { .. } => false,
                    }
            })
        {
            return Err("Invalid preview list".into());
        }
        Ok(())
    }
}

#[derive(Debug, Clone)]
pub struct Skin {
    pub dir: PathBuf,
    pub meta: Manifest,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Package {
    manifest: Manifest,
    files: BTreeMap<String, String>,
}

pub fn home() -> Result<PathBuf> {
    AppConfig::user_config_path()
        .and_then(|p| p.parent().map(Path::to_owned))
        .ok_or_else(|| "Cannot find CC user directory".into())
}

pub fn read_limit(path: &Path, max: usize) -> Result<Vec<u8>> {
    if !path.symlink_metadata()?.is_file() {
        return Err(format!("Expected regular file: {}", path.display()).into());
    }
    let mut data = Vec::new();
    fs::File::open(path)?
        .take(max as u64 + 1)
        .read_to_end(&mut data)?;
    if data.len() > max {
        return Err("File exceeds size limit".into());
    }
    Ok(data)
}

pub fn write_atomic(path: &Path, content: &[u8]) -> Result<()> {
    let parent = path.parent().ok_or("Missing parent directory")?;
    fs::create_dir_all(parent)?;
    let mut file = tempfile::NamedTempFile::new_in(parent)?;
    file.write_all(content)?;
    file.as_file().sync_all()?;
    file.persist(path)?;
    Ok(())
}

impl Skin {
    pub fn read(dir: &Path) -> Result<Self> {
        let meta: Manifest =
            serde_json::from_slice(&read_limit(&dir.join("skin.json"), 64 * 1024)?)?;
        meta.validate()?;
        Ok(Self {
            dir: dir.to_owned(),
            meta,
        })
    }

    pub fn design(&self) -> Result<SkinSource> {
        let asset = |s: &str| self.dir.join(s);
        let source = match self.meta.mode {
            Mode::Sprite => SkinSource::ExternalSprite(Box::new(SkinAtlas::load_from_files(
                &asset("sprite.png"),
                Some(&asset("sprite.json")),
            )?)),
            Mode::Cel => SkinSource::Cel(Box::new(CelModel::load(&asset("model.json"))?)),
        };
        for p in &self.meta.previews {
            if let Preview::Clip { clip, .. } = p {
                let valid = match &source {
                    SkinSource::ExternalSprite(a) => a.meta.animations.contains_key(clip),
                    SkinSource::Cel(c) => c.has_clip(clip),
                    SkinSource::ProceduralVector => false,
                };
                if !valid {
                    return Err(format!("Unknown preview clip: {clip}").into());
                }
            }
        }
        Ok(source)
    }

    pub fn pack(&self) -> Result<Vec<u8>> {
        let mut files = BTreeMap::new();
        for &key in self.meta.mode.assets() {
            files.insert(
                key.to_owned(),
                STANDARD.encode(read_limit(&self.dir.join(key), LIMIT)?),
            );
        }
        self.design()?;
        let bytes = serde_json::to_vec(&Package {
            manifest: self.meta.clone(),
            files,
        })?;
        if bytes.len() > LIMIT {
            return Err("Skin package exceeds 16 MiB".into());
        }
        Ok(bytes)
    }
}

pub fn list(home: &Path) -> BTreeMap<String, Skin> {
    let mut skins: BTreeMap<String, Skin> = BTreeMap::new();
    let Ok(entries) = fs::read_dir(home.join("skins")) else {
        return skins;
    };
    for entry in entries.flatten() {
        if entry.file_type().is_ok_and(|t| t.is_dir())
            && !entry.file_name().to_string_lossy().starts_with('.')
            && let Ok(s) = Skin::read(&entry.path())
            && entry.file_name().to_string_lossy() == format!("{}@{}", s.meta.id, s.meta.version)
            && skins
                .get(&s.meta.id)
                .is_none_or(|current| current.meta.version < s.meta.version)
        {
            skins.insert(s.meta.id.clone(), s);
        }
    }
    skins
}

pub fn install(home: &Path, bytes: &[u8], origin: Option<&str>) -> Result<Skin> {
    if bytes.len() > LIMIT {
        return Err("Skin package exceeds 16 MiB".into());
    }
    install_package(home, serde_json::from_slice(bytes)?, origin)
}

pub fn import_newer(home: &Path, path: &Path) -> Result<bool> {
    let p: Package = serde_json::from_slice(&read_limit(path, LIMIT)?)?;
    p.manifest.validate()?;
    if list(home)
        .get(&p.manifest.id)
        .is_some_and(|s| s.meta.version >= p.manifest.version)
    {
        return Ok(false);
    }
    install_package(home, p, None)?;
    Ok(true)
}

fn install_package(home: &Path, p: Package, origin: Option<&str>) -> Result<Skin> {
    let m = &p.manifest;
    m.validate()?;
    if let Some(existing) = list(home).get(&m.id) {
        if existing.meta.version >= m.version {
            return Err(format!("{} {} already installed", m.id, existing.meta.version).into());
        }
        if let Some(remote) = origin
            && !crate::workshop::same_origin(existing, remote)
        {
            return Err("A local skin with this ID cannot be replaced by a workshop skin".into());
        }
    }
    if p.files.len() != m.mode.assets().len() {
        return Err("Unexpected skin assets".into());
    }
    let library = home.join("skins");
    fs::create_dir_all(&library)?;
    let tmp = tempfile::tempdir_in(&library)?;
    let path = tmp.path();
    for &key in m.mode.assets() {
        let content = STANDARD.decode(p.files.get(key).ok_or("Missing skin asset")?)?;
        fs::write(path.join(key), content)?;
    }
    let dest = library.join(format!("{}@{}", m.id, m.version));
    fs::write(path.join("skin.json"), serde_json::to_vec_pretty(m)?)?;
    if let Some(source) = origin {
        fs::write(path.join(".origin"), source)?;
    }
    let mut skin = Skin::read(path)?;
    skin.design()?;
    fs::rename(path, &dest)?;
    skin.dir = dest;
    Ok(skin)
}

pub fn install_local(home: &Path, path: &Path) -> Result<Skin> {
    let bytes = if path.is_dir() {
        Skin::read(path)?.pack()?
    } else {
        read_limit(path, LIMIT)?
    };
    install(home, &bytes, None)
}

pub fn export(home: &Path, skin: &Skin) -> Result<PathBuf> {
    let file = home
        .join("exports")
        .join(format!("{}-{}.ccskin", skin.meta.id, skin.meta.version));
    write_atomic(&file, &skin.pack()?)?;
    Ok(file)
}

pub fn cli(command: &str, args: &[std::ffi::OsString]) -> Result<()> {
    use crate::workshop;
    let root = home()?;
    let id = || {
        args.first()
            .and_then(|v| v.to_str())
            .ok_or("Expected a skin ID")
    };
    let load = || -> Result<Skin> {
        let path = Path::new(args.first().ok_or("Expected skin folder or ID")?);
        if path.is_dir() {
            return Skin::read(path);
        }
        list(&root)
            .remove(id()?)
            .ok_or_else(|| "Unknown skin".into())
    };
    let show = |s: &Skin| {
        println!(
            "{}\t{}\t{:?}\t{}",
            s.meta.id, s.meta.version, s.meta.mode, s.meta.name
        )
    };
    match command {
        "--login" => {
            let locale = cat_core::i18n::current_locale();
            let user = workshop::login(&root, |code| {
                println!("{}", workshop::verification_message(locale, code))
            })?;
            println!("{}", workshop::account_message(locale, &user));
        }
        "--logout" => workshop::logout(&root)?,
        "--list-skins" => {
            for s in list(&root).values() {
                show(s);
            }
        }
        "--install-skin" => show(&install_local(
            &root,
            Path::new(args.first().ok_or("Expected folder or .ccskin file")?),
        )?),
        "--validate-skin" => {
            let s = load()?;
            s.design()?;
            show(&s);
        }
        "--share-skin" => println!("{}", export(&root, &load()?)?.display()),
        "--publish-skin" => {
            let s = load()?;
            workshop::publish(&root, &s, None)?;
            show(&s);
        }
        "--workshop" => {
            for e in workshop::catalog()? {
                println!("{}\t{}", e.id, e.label());
            }
        }
        "--get-skin" => {
            let target = id()?;
            let entry = workshop::catalog()?
                .into_iter()
                .find(|s| s.id == target)
                .ok_or("Unknown workshop skin")?;
            show(&workshop::get(&root, &entry)?);
        }
        "--update-skins" => println!("Updated {}", workshop::update(&root)?),
        _ => return Err("Unknown CC command".into()),
    }
    Ok(())
}

#[cfg(test)]
mod tests;
