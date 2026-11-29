// Used only by isolated Windows acceptance processes. The caller owns the
// read-only test hive and both temporary Downloads folders.
pub fn use_fixture_hive() {
    type Key = *mut std::ffi::c_void;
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
    let prefix = std::env::var("DEVSWEEP_DOWNLOADS_HIVE").unwrap();
    let suffix = prefix
        .strip_prefix(r"Software\DevSweepTests\Issue21-")
        .unwrap();
    assert!(suffix.len() == 32 && suffix.bytes().all(|b| b.is_ascii_hexdigit()));
    let user = -2147483647isize as Key;
    let users = -2147483645isize as Key;
    let name: Vec<u16> = prefix.encode_utf16().chain([0]).collect();
    let mut owned = std::ptr::null_mut();
    // SAFETY: all paths originate in the test-owned namespace, and the
    // replacement handles affect only the current process.
    unsafe {
        assert_eq!(
            RegOpenKeyExW(user, name.as_ptr(), 0, 0x20019, &mut owned),
            0
        );
        assert_eq!(RegOverridePredefKey(user, owned), 0);
        assert_eq!(RegOverridePredefKey(users, owned), 0);
        assert_eq!(RegCloseKey(owned), 0);
    }
}
