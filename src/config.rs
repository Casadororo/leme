//! O que é de quem usa: `~/.config/leme/` (config, entidades, repositórios) e `~/.local/share/leme/`.

use crate::Res;
use crate::entities::Extractor;
use crate::recall::Rank;
use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
use std::path::{Path, PathBuf};

/// O piso da recência: com 0 (a fórmula pura) o recall@5 da avaliação foi 27%; com 0,9, 73%.
pub const FLOOR: f64 = 0.9;

pub struct Config {
    /// A conta do Claude Code de onde vêm o histórico e os transcripts.
    pub claude_dir: PathBuf,
    /// `~/.local/share/leme`: log, banco e avaliação.
    pub data_dir: PathBuf,
    /// Como o ranking de texto livre esfria (`s_dias` e `piso_recencia`).
    pub rank: Rank,
    /// Fuso das datas mostradas, em horas.
    pub tz_hours: i64,
    pub repos: Vec<(String, PathBuf)>,
    pub extractor: Extractor,
    /// Modelo e esforço padrão dos cérebros (`modelo`, `esforco`); o cartão troca o modelo.
    pub model: String,
    pub effort: String,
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
        let num = |k: &str| {
            main.get(k)
                .and_then(|v| v.as_float().or(v.as_integer().map(|i| i as f64)))
        };
        let mut repos: Vec<(String, PathBuf)> = read_toml(&conf.join("repos.toml"))?
            .into_iter()
            .filter_map(|(k, v)| Some((k, expand(v.as_str()?, &home))))
            .collect();
        // O prefixo mais longo primeiro, para `loja-admin/` não virar `loja/` + resto.
        repos.sort_by_key(|(_, p)| std::cmp::Reverse(p.as_os_str().len()));
        let extractor = Extractor::new(&read_toml(&conf.join("entities.toml"))?, &repos, &home)?;
        let text = |k: &str, default: &str| {
            main.get(k)
                .and_then(|v| v.as_str())
                .unwrap_or(default)
                .to_string()
        };
        Ok(Config {
            claude_dir: main
                .get("config_dir")
                .and_then(|v| v.as_str())
                .map_or(home.join(".claude"), |s| expand(s, &home)),
            data_dir,
            rank: Rank {
                s_days: num("s_dias").unwrap_or(14.0),
                floor: num("piso_recencia").unwrap_or(FLOOR),
            },
            tz_hours: num("fuso_horas").unwrap_or(0.0) as i64,
            repos,
            extractor,
            model: text("modelo", "sonnet"),
            effort: text("esforco", "low"),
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

    /// O nome curto do repositório de uma pasta, pelo `repos.toml`; senão, o nome da pasta.
    pub fn project_name(&self, project: &str) -> String {
        let p = Path::new(project);
        self.repos
            .iter()
            .find(|(_, dir)| p.starts_with(dir))
            .map(|(name, _)| name.rsplit('/').next().unwrap_or(name).to_string())
            .unwrap_or_else(|| {
                p.file_name()
                    .map_or(project.to_string(), |s| s.to_string_lossy().into_owned())
            })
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
