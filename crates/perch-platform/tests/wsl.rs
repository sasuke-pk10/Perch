//! WSL 側への導入・入れ替え・取り除きを、手元のシェルと代役の `perch` で確かめる。
#![cfg(unix)]

use std::fs;

use perch_platform::{
    link::{OUTDATED, Sources},
    wsl::Wsl,
};

#[test]
fn 版が違えば知らせ_入れ替えるとつながり_取り除ける() {
    let home = std::env::temp_dir().join(format!("perch-install-{}", std::process::id()));
    let resources = home.join("resources");
    fs::create_dir_all(&resources).unwrap();
    let put = |build: &str| {
        let program = format!("#!/bin/sh\necho \"{build} $1\" >>\"$HOME/log\"\n");
        for machine in ["x86_64", "aarch64"] {
            fs::write(resources.join(format!("perch-{machine}")), &program).unwrap();
        }
        Wsl::new(&resources, home.join("wake"), build)
    };
    // このファイルのテストは1つだけなので、ほかと取り合わない。
    unsafe { std::env::set_var("HOME", &home) };
    let code = |wsl: &Wsl| wsl.bridge("local").status().unwrap().code();

    let old = put("a");
    old.install("local").unwrap();
    assert!(old.is_installed("local").unwrap());
    assert_eq!(code(&old), Some(0));

    let new = put("b");
    assert_eq!(code(&new), Some(OUTDATED));
    new.update("local").unwrap();
    assert_eq!(code(&new), Some(0));
    new.remove("local").unwrap();
    let log = fs::read_to_string(home.join("log")).unwrap();
    assert_eq!(log, "a setup\na bridge\nb setup\nb bridge\nb remove\n");
    fs::remove_dir_all(home).unwrap();
}
