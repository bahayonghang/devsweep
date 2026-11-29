// Used only in isolated Windows acceptance processes with disposable registry keys.
pub fn use_fixture_hives() {
    use std::ffi::c_void;
    type Key = *mut c_void;
    #[link(name = "advapi32")]
    unsafe extern "system" {
        fn RegOpenKeyExW(
            parent: Key,
            subkey: *const u16,
            options: u32,
            flags: u32,
            key: *mut Key,
        ) -> i32;
        fn RegOverridePredefKey(parent: Key, replacement: Key) -> i32;
        fn RegCloseKey(key: Key) -> i32;
    }
    let prefix = std::env::var("DEVSWEEP_COMMUNICATION_HIVE").unwrap();
    let suffix = prefix
        .strip_prefix(r"Software\DevSweepTests\Issue17-")
        .unwrap();
    assert_eq!(suffix.len(), 32);
    assert!(suffix.bytes().all(|b| b.is_ascii_hexdigit()));
    let current_user = -2147483647isize as Key;
    let local_machine = -2147483646isize as Key;
    let open = |name| {
        let path: Vec<_> = format!(r"{prefix}\{name}")
            .encode_utf16()
            .chain([0])
            .collect();
        let mut key = std::ptr::null_mut();
        // SAFETY: the terminated path and out pointer live throughout this call.
        assert_eq!(
            unsafe { RegOpenKeyExW(current_user, path.as_ptr(), 0, 0x20019, &mut key) },
            0
        );
        key
    };
    let machine = open("Machine");
    let user = open("User");
    // SAFETY: both handles refer to existing read-only fixture keys, opened before redirection.
    unsafe {
        assert_eq!(RegOverridePredefKey(local_machine, machine), 0);
        assert_eq!(RegOverridePredefKey(current_user, user), 0);
        assert_eq!(RegCloseKey(machine), 0);
        assert_eq!(RegCloseKey(user), 0);
    }
}

/// Restore the native DirectX and font registrations after the isolated scan.
pub fn restore_hives() {
    #[link(name = "advapi32")]
    unsafe extern "system" {
        fn RegOverridePredefKey(
            parent: *mut std::ffi::c_void,
            replacement: *mut std::ffi::c_void,
        ) -> i32;
    }
    // SAFETY: a null replacement restores the two predefined handles in this process.
    unsafe {
        assert_eq!(
            RegOverridePredefKey(-2147483646isize as _, std::ptr::null_mut()),
            0
        );
        assert_eq!(
            RegOverridePredefKey(-2147483647isize as _, std::ptr::null_mut()),
            0
        );
    }
}
