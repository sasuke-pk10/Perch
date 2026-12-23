//! WSL 側で動く perch。CLI を包む `wrap`、起きたことを伝える `hook`、画面側とつなぐ `bridge`、
//! 利用者のホームへの導入と削除を行う `setup` と `remove` からなる。

pub mod bridge;
pub mod control;
pub mod dialog;
pub mod drive;
pub mod hook;
pub mod inject;
pub mod input;
pub mod menu;
pub mod pty;
pub mod register;
pub mod relay;
pub mod screen;
pub mod session;
pub mod setup;
pub mod signal;
pub mod transcript;
pub mod wrap;
