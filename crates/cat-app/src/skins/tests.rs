use super::*;
use serde_json::json;

fn fixture() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/galleon")
}

#[test]
fn packages_have_only_the_design_not_local_settings() {
    let skin = Skin::read(&fixture()).unwrap();
    let bytes = skin.pack().unwrap();
    let pkg: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(pkg["files"].as_object().unwrap().len(), 2);
    assert!(pkg["files"]["sprite.png"].is_string());
    assert!(pkg["files"]["config.toml"].is_null());
    let root = tempfile::tempdir().unwrap();
    let installed = install(root.path(), &bytes, None).unwrap();
    let id = &skin.meta.id;
    assert_eq!(list(root.path())[id].dir, installed.dir);
    assert!(install(root.path(), &bytes, None).is_err());
    assert_eq!(
        fs::read(installed.dir.join("sprite.png")).unwrap(),
        fs::read(fixture().join("sprite.png")).unwrap()
    );
    let mut bad = pkg;
    bad["manifest"]["version"] = json!("9.0.0");
    bad["files"]["../escape"] = json!("XQ==");
    assert!(install(root.path(), &serde_json::to_vec(&bad).unwrap(), None).is_err());
    assert_eq!(list(root.path())[id].dir, installed.dir);
}

#[test]
fn malformed_new_version_never_replaces_a_working_skin() {
    let root = tempfile::tempdir().unwrap();
    let bytes = Skin::read(&fixture()).unwrap().pack().unwrap();
    let installed = install(root.path(), &bytes, None).unwrap();
    let mut pkg: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    pkg["manifest"]["version"] = json!("8.0.0");
    pkg["files"]["sprite.json"] = json!(STANDARD.encode(b"{}"));
    assert!(install(root.path(), &serde_json::to_vec(&pkg).unwrap(), None).is_err());
    assert_eq!(list(root.path())[&installed.meta.id].dir, installed.dir);
}

#[test]
fn reject_unsafe_or_unusable_designs() {
    let valid: serde_json::Value =
        serde_json::from_slice(&fs::read(fixture().join("skin.json")).unwrap()).unwrap();
    for (key, bad) in [
        ("id", json!("../../invalid")),
        ("schema", json!(3)),
        ("name", json!("x\ny")),
        ("version", json!("2.1.0-beta")),
        ("mode", json!("javascript")),
        ("scale", json!(0.)),
        ("movement", json!({"slow":100,"run":20})),
        ("anchor", json!([0, 100000])),
        ("previews", json!([{"event":"exec","name":"invalid"}])),
    ] {
        let mut v = valid.clone();
        v[key] = bad;
        let parsed = serde_json::from_value::<Manifest>(v)
            .map_err(|e| e.to_string())
            .and_then(|m| m.validate());
        assert!(parsed.is_err(), "{key}");
    }
}

#[test]
fn local_and_workshop_installations_stay_separate() {
    let root = tempfile::tempdir().unwrap();
    let mut s = Skin::read(&fixture().with_file_name("galleon-cel")).unwrap();
    let original = install(root.path(), &s.pack().unwrap(), None).unwrap();
    assert!(matches!(original.design().unwrap(), SkinSource::Cel(_)));
    s.meta.version.patch += 1;
    let new = s.pack().unwrap();
    assert!(install(root.path(), &new, Some("workshop")).is_err());
    assert_eq!(list(root.path())[&s.meta.id].dir, original.dir);
    let remote = tempfile::tempdir().unwrap();
    install(remote.path(), &original.pack().unwrap(), Some("workshop")).unwrap();
    assert!(install(remote.path(), &new, Some("other")).is_err());
    install(remote.path(), &new, Some("workshop")).unwrap();
    assert_eq!(list(remote.path())[&s.meta.id].meta.version, s.meta.version);
}

#[test]
fn per_skin_overrides_and_previews_do_not_leak_into_builtins() {
    let root = tempfile::tempdir().unwrap();
    let mut s = Skin::read(&fixture().with_file_name("galleon-cel")).unwrap();
    s.meta.anchor = [9., -6.];
    let installed = install(root.path(), &s.pack().unwrap(), None).unwrap();
    let file = root.path().join("config.toml");
    fs::write(
        &file,
        format!(
            "[cat]\nscale=1.25\n[skin]\nmanifest='{}'\n",
            installed.dir.join("skin.json").display()
        ),
    )
    .unwrap();
    let (mut cfg, mut path) = AppConfig::load(Some(&file));
    let mut world = CatWorld::new(cfg.to_physics_params());
    cfg.load_skin(&mut world, path.as_deref());
    assert_eq!(world.params.anchor_offset, (9., -6.));
    assert_eq!(world.movement(), s.meta.movement);
    assert_eq!(cfg.cat.scale, s.meta.scale);
    for expected in [
        "wave",
        "confused",
        "tea",
        "sneeze_tea",
        "doze",
        "rest",
        "wake",
    ] {
        let previews = &cfg.current.as_ref().unwrap().meta.previews;
        let entry = previews
            .iter()
            .find(|p| matches!(p, Preview::Clip {clip,..} if clip==expected))
            .unwrap();
        entry.show(&mut world);
        assert_eq!(world.snapshot().preview.unwrap().name(), expected);
    }
    cfg.set_scale(0.75, &mut path);
    assert_eq!(AppConfig::load(Some(&file)).0.cat.scale, 0.75);
    AppConfig::select(&mut path, "builtin:black").unwrap();
    let (cfg, _) = AppConfig::load(Some(&file));
    assert!(cfg.current.is_none());
    assert_eq!(cfg.cat.scale, 1.25);
    assert!(matches!(
        cfg.load_skin(&mut world, path.as_deref()),
        SkinSource::ProceduralVector
    ));
    assert!(world.snapshot().preview.is_none());
    assert_eq!(world.movement(), MovementProfile::default());
}
