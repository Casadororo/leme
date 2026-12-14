//! O que é de quem usa: `~/.config/leme/` (config, entidades, repositórios) e `~/.local/share/leme/`.

use crate::Res;
use crate::entities::Extractor;
use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
use std::path::{Path, PathBuf};

pub struct Config {
    /// A conta do Claude Code de onde vêm o histórico e os transcripts.
    pub claude_dir: PathBuf,
    /// `~/.local/share/leme`: log, banco e avaliação.
    pub data_dir: PathBuf,
    pub extractor: Extractor,
}

pub fn expand(p: &str, home: &Path) -> PathBuf {
    match p.strip_prefix('~') {
        Some(r) if r.is_empty() || r.starts_with('/') => home.join(r.trim_start_matches('/')),
        _ => PathBuf::from(p),
    }
}

fn read_toml(path: &Path) -> Res<toml::Table> {
    match std::fs::read_to_string(path) {
        Ok(s) => Ok(s.parse().map_err(|e| format!("{}: {e}", path.display()))?),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(toml::Table::new()),
        Err(e) => Err(format!("{}: {e}", path.display()).into()),
    }
}

impl Config {
    /// `LEME_CONFIG` e `LEME_DATA` trocam as pastas (testes, uma segunda instalação).
    pub fn load() -> Res<Config> {
        let home = PathBuf::from(std::env::var_os("HOME").ok_or("HOME sem valor")?);
        let conf = std::env::var_os("LEME_CONFIG").map_or(home.join(".config/leme"), PathBuf::from);
        let data_dir =
            std::env::var_os("LEME_DATA").map_or(home.join(".local/share/leme"), PathBuf::from);
        let main = read_toml(&conf.join("config.toml"))?;
        let mut repos: Vec<(String, PathBuf)> = read_toml(&conf.join("repos.toml"))?
            .into_iter()
            .filter_map(|(k, v)| Some((k, expand(v.as_str()?, &home))))
            .collect();
        // O prefixo mais longo primeiro, para `loja-admin/` não virar `loja/` + resto.
        repos.sort_by_key(|(_, p)| std::cmp::Reverse(p.as_os_str().len()));
        let extractor = Extractor::new(&read_toml(&conf.join("entities.toml"))?, &repos, &home)?;
        Ok(Config {
            claude_dir: main
                .get("config_dir")
                .and_then(|v| v.as_str())
                .map_or(home.join(".claude"), |s| expand(s, &home)),
            data_dir,
            extractor,
        })
    }

    /// Cria a pasta de dados com permissão 0700.
    pub fn ensure_data_dir(&self) -> Res<()> {
        std::fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(self.data_dir.join("log"))?;
        std::fs::set_permissions(&self.data_dir, std::fs::Permissions::from_mode(0o700))?;
        Ok(())
    }

    pub fn db_path(&self) -> PathBuf {
        self.data_dir.join("leme.db")
    }
}

#[cfg(test)]
mod tests {
    use super::expand;
    use std::path::Path;

    #[test]
    fn expands_home() {
        let h = Path::new("/home/x");
        assert_eq!(expand("~/.claude", h), Path::new("/home/x/.claude"));
        assert_eq!(expand("~", h), Path::new("/home/x"));
        assert_eq!(expand("/abs", h), Path::new("/abs"));
        assert_eq!(expand("~outro/a", h), Path::new("~outro/a"));
    }
}
