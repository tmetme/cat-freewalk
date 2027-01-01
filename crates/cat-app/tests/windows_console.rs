#![cfg(windows)]

#[test]
fn windows_executable_starts_without_a_console() {
    // The OS makes this decision from the PE optional header, before main.
    let exe = std::fs::read(env!("CARGO_BIN_EXE_cat-cursor")).unwrap();
    let pe = u32::from_le_bytes(exe[0x3c..0x40].try_into().unwrap()) as usize;
    assert_eq!(&exe[pe..pe + 4], b"PE\0\0");
    let subsystem = pe + 24 + 68;
    const IMAGE_SUBSYSTEM_WINDOWS_GUI: u16 = 2;
    assert_eq!(
        u16::from_le_bytes(exe[subsystem..subsystem + 2].try_into().unwrap()),
        IMAGE_SUBSYSTEM_WINDOWS_GUI,
        "double-clicking CC must not open a console"
    );
}
