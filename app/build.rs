use std::{env, fs, path::Path};

fn main() {
    // 同梱する WSL 側の perch が変わったら、導入済みのものを入れ替える印にする。
    println!("cargo:rerun-if-changed=resources");
    let mut hash = 0xcbf2_9ce4_8422_2325_u64;
    for name in ["perch-x86_64", "perch-aarch64"] {
        for byte in fs::read(Path::new("resources").join(name)).unwrap_or_default() {
            hash = (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3);
        }
    }
    println!(
        "cargo:rustc-env=PERCH_AGENT_BUILD={}-{hash:016x}",
        env::var("CARGO_PKG_VERSION").unwrap_or_default()
    );
    tauri_build::build();
}
