use nes_scene::Material3D;
#[test]
fn first_slot_is_never_unbound() {
    for mut table in [
        nes_scene::ResourceTable::default(),
        nes_scene::ResourceTable::new(),
    ] {
        let id = Material3D::declare(&mut table, "first.mat3d").unwrap();
        assert_eq!(id.get(), 1);
        assert_eq!(Material3D::declare(&mut table, "first.mat3d").unwrap(), id);
    }
}
#[test]
fn format_roundtrip_and_validation() {
    for text in [
        "mat3d-v1 lit ffeedd 1.25 0.1 1",
        "mat3d-v1 unlit 234567 0 0 0",
        "mat3d-v1 pbr ffb542 0 1 0.25",
    ] {
        let mat = text.parse::<Material3D>().unwrap();
        assert_eq!(mat.to_string(), text);
        assert_eq!(mat.to_string().parse::<Material3D>().unwrap(), mat);
    }
    for bad in [
        "mat3d-v1 lit 112233 NaN 0 1",
        "mat3d-v1 lit 112233 -1 0 1",
        "mat3d-v1 lit 112233 0 1.1 1",
        "mat3d-v1 lit 112233 0 0 inf",
        "mat3d-v1 lit zzzzzz 0 0 1",
        "mat3d-v1 unknown 112233 0 0 1",
        "mat3d-v1 lit 112233 0 0 1 extra",
    ] {
        assert!(bad.parse::<Material3D>().is_err());
    }
}
