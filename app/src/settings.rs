//! 利用者の設定。アプリ専用のフォルダーに1つの JSON で置く。

use std::{fs, io, path::PathBuf, sync::Mutex, time::Duration};

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Settings {
    /// `bird` か `dot`。
    pub look: String,
    pub volume: f64,
    pub projects: Vec<ProjectName>,
    /// 作業しているモニターへ移る。false ならいつもメインに出す。
    pub follow_screen: bool,
    pub auto_check: bool,
    pub check_every: CheckEvery,
}

/// 自動更新で、新しい版を探す間隔。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum CheckEvery {
    SixHours,
    Day,
    Week,
}

impl CheckEvery {
    pub fn period(self) -> Duration {
        let hours = match self {
            Self::SixHours => 6,
            Self::Day => 24,
            Self::Week => 24 * 7,
        };
        Duration::from_secs(hours * 60 * 60)
    }
}

/// このフォルダーとその中で起動した CLI に、名前を付ける。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectName {
    pub folder: String,
    pub name: String,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            look: "bird".into(),
            volume: 0.5,
            projects: Vec::new(),
            follow_screen: true,
            auto_check: true,
            check_every: CheckEvery::Day,
        }
    }
}

pub struct Store {
    path: PathBuf,
    current: Mutex<Settings>,
}

impl Store {
    /// 読めない設定は使わず既定値で動く。次に保存するまで、元のファイルは残る。
    pub fn open(path: PathBuf) -> Self {
        let current = fs::read(&path)
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default();
        Self {
            path,
            current: Mutex::new(current),
        }
    }

    /// 一度も保存していないか。最初の起動では、WSL へ入れる画面から始める。
    pub fn is_new(&self) -> bool {
        !self.path.exists()
    }

    pub fn get(&self) -> Settings {
        self.current
            .lock()
            .map(|current| current.clone())
            .unwrap_or_default()
    }

    pub fn set(&self, settings: Settings) -> io::Result<()> {
        if let Some(dir) = self.path.parent() {
            fs::create_dir_all(dir)?;
        }
        // 書いている途中で落ちても、前の設定を失わない。
        let new = self.path.with_extension("new");
        fs::write(&new, serde_json::to_vec_pretty(&settings)?)?;
        fs::rename(new, &self.path)?;
        if let Ok(mut current) = self.current.lock() {
            *current = settings;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 保存した設定を読み直せ_壊れていれば既定値になる() {
        let path = std::env::temp_dir().join(format!("perch-settings-{}.json", std::process::id()));
        let settings = Settings {
            look: "dot".into(),
            ..Settings::default()
        };
        Store::open(path.clone()).set(settings.clone()).unwrap();
        assert_eq!(Store::open(path.clone()).get(), settings);
        fs::write(&path, r#"{"volume":0.2}"#).unwrap();
        assert_eq!(Store::open(path.clone()).get().look, "bird");
        // 1.0.0 で保存した設定は、足した項目だけを既定値で補う。
        fs::write(
            &path,
            r#"{"look":"dot","volume":0.2,"projects":[{"folder":"~/a","name":"A"}]}"#,
        )
        .unwrap();
        let old = Store::open(path.clone()).get();
        assert_eq!((old.look.as_str(), old.projects.len()), ("dot", 1));
        assert!(old.follow_screen && old.auto_check);
        fs::write(&path, "壊れた").unwrap();
        assert_eq!(Store::open(path.clone()).get(), Settings::default());
        fs::remove_file(path).unwrap();
    }
}
