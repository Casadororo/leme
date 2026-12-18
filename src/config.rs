//! O que é de quem usa: `~/.config/leme/` (config, entidades, repositórios) e `~/.local/share/leme/`.

use crate::Res;
use crate::entities::Extractor;
use crate::recall::Rank;
use std::ops::Not;
use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
use std::path::{Path, PathBuf};

/// O modelo e o esforço de cada tipo de tarefa, da medição da fase 4 (`docs/medidas.md`, seção 6):
/// o agente que o leme sobe e o trabalhador de pesquisa usam o do tipo dele. `[tarefas.<tipo>]` no
/// `config.toml` troca um (`modelo`, `esforco`); o operador força outro no pedido. Nas 42 execuções,
/// os três modelos acertaram tudo, e o Haiku custou 5% do Opus. Implementar fica no Sonnet: a
/// medição só cobriu mudanças pequenas, e o agente que trabalha horas num PR não foi medido.
pub const TASKS: [(&str, &str, &str); 4] = [
    ("entender", "haiku", "high"),
    ("planejar", "haiku", "high"),
    ("implementar", "sonnet", "high"),
    ("revisar", "haiku", "high"),
];

/// O piso da recência: com 0 (a fórmula pura) o recall@5 da avaliação foi 27%; com 0,9, 73%.
pub const FLOOR: f64 = 0.9;

#[derive(Clone)]
pub struct Config {
    /// A conta do Claude Code de onde vêm o histórico e os transcripts.
    pub claude_dir: PathBuf,
    /// `~/.local/share/leme`: log, banco e avaliação.
    pub data_dir: PathBuf,
    /// `~/.config/leme`: a configuração, e as configurações do app (`settings.rs`).
    pub conf_dir: PathBuf,
    /// Como o ranking de texto livre esfria (`s_dias` e `piso_recencia`).
    pub rank: Rank,
    /// Fuso das datas mostradas, em horas.
    pub tz_hours: i64,
    pub repos: Vec<(String, PathBuf)>,
    pub extractor: Extractor,
    /// O modelo e o esforço da sessão única (`modelo_sessao`, `esforco_sessao`).
    pub model: String,
    pub effort: String,
    /// O trabalhador de pesquisa (`aprofundar`).
    pub deep: Deep,
    /// O modelo e o esforço do turno difícil (`pensar_fundo`).
    pub strong: Strong,
    /// O modelo e o esforço de cada tipo de tarefa (`TASKS`, trocados por `[tarefas.<tipo>]`).
    pub tasks: Vec<(String, String, String)>,
    /// O conector de cards da conta (`cards.toml`).
    pub cards: Cards,
    /// As frentes ligadas (`links.toml`): cada ligação junta frentes que mexem no mesmo código.
    pub links: Vec<Link>,
}

/// `[[ligacao]]` do `links.toml`: as frentes e o porquê.
#[derive(Clone)]
pub struct Link {
    pub fronts: Vec<String>,
    pub why: String,
}

/// `cards.toml`: as ferramentas do conector de cards (o nome inteiro, `mcp__<conector>__<nome>`) e o
/// argumento que leva o texto do card. Não há mapa de quadros: o cérebro escolhe o quadro a cada
/// pedido. Fica na configuração privada: o nome do conector é da organização.
#[derive(Default, Clone)]
pub struct Cards {
    pub create: String,
    pub read: String,
    /// As ferramentas do leitor de cards do cérebro (`leitura`), só de leitura: um card com os
    /// comentários, o estado de um quadro, a lista dos quadros, a caixa de entrada. Vazio, o `ler`.
    pub reading: Vec<String>,
    pub text_field: String,
    /// O nome do lugar dos cards, para o botão «Abrir no …» (`rotulo`); vazio, o host do link.
    pub link_label: String,
}

/// O modelo, o esforço e o teto de custo por chamada do trabalhador de pesquisa (`modelo_fundo`,
/// `esforco_fundo`, `teto_fundo_usd`).
#[derive(Clone)]
pub struct Deep {
    pub model: String,
    pub effort: String,
    pub cap_usd: f64,
}

/// O modelo e o esforço que o cérebro usa no resto de um turno difícil, quando chama
/// `pensar_fundo` (`modelo_forte`, `esforco_forte`): a troca é no mesmo processo, na mesma sessão
/// (`brain::Brain::turn`), e o turno seguinte volta ao modelo da frente.
#[derive(Clone)]
pub struct Strong {
    pub model: String,
    pub effort: String,
}

impl Default for Strong {
    fn default() -> Strong {
        Strong {
            model: "opus".into(),
            effort: "high".into(),
        }
    }
}

impl Default for Deep {
    fn default() -> Deep {
        // O trabalhador de pesquisa lê e entende: o modelo e o esforço da tarefa «entender».
        let (_, model, effort) = TASKS[0];
        Deep {
            model: model.into(),
            effort: effort.into(),
            cap_usd: 1.0,
        }
    }
}

pub fn expand(p: &str, home: &Path) -> PathBuf {
    match p.strip_prefix('~') {
        Some(r) if r.is_empty() || r.starts_with('/') => home.join(r.trim_start_matches('/')),
        _ => PathBuf::from(p),
    }
}

/// A tabela `TASKS` com o que o `[tarefas.<tipo>]` do `config.toml` troca.
fn tasks(main: &toml::Table) -> Vec<(String, String, String)> {
    let t = main.get("tarefas").and_then(|v| v.as_table());
    TASKS
        .iter()
        .map(|(kind, model, effort)| {
            let k = t.and_then(|t| t.get(*kind)).and_then(|v| v.as_table());
            let s = |key: &str, d: &str| {
                k.and_then(|k| k.get(key))
                    .and_then(|v| v.as_str())
                    .unwrap_or(d)
                    .to_string()
            };
            (kind.to_string(), s("modelo", model), s("esforco", effort))
        })
        .collect()
}

fn read_toml(path: &Path) -> Res<toml::Table> {
    match std::fs::read_to_string(path) {
        Ok(s) => Ok(s.parse().map_err(|e| format!("{}: {e}", path.display()))?),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(toml::Table::new()),
        Err(e) => Err(format!("{}: {e}", path.display()).into()),
    }
}

impl Config {
    /// O modelo e o esforço de um tipo de tarefa; um tipo desconhecido vale o de implementar.
    pub fn task(&self, kind: &str) -> (&str, &str) {
        let pick = |k: &str| self.tasks.iter().find(|(t, _, _)| t == k);
        let (_, model, effort) = pick(kind)
            .or_else(|| pick("implementar"))
            .expect("a tabela tem implementar");
        (model, effort)
    }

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
            conf_dir: conf.clone(),
            rank: Rank {
                s_days: num("s_dias").unwrap_or(14.0),
                floor: num("piso_recencia").unwrap_or(FLOOR),
            },
            tz_hours: num("fuso_horas").unwrap_or(0.0) as i64,
            repos,
            extractor,
            // A sessão única: Sonnet com esforço médio (`modelo_sessao`, `esforco_sessao`); o
            // `pensar_fundo` sobe para o modelo forte só no turno difícil.
            model: text("modelo_sessao", &text("modelo", "sonnet")),
            effort: text("esforco_sessao", "medium"),
            deep: {
                let d = Deep::default();
                Deep {
                    model: text("modelo_fundo", &d.model),
                    effort: text("esforco_fundo", &d.effort),
                    cap_usd: num("teto_fundo_usd").unwrap_or(d.cap_usd),
                }
            },
            strong: {
                let s = Strong::default();
                Strong {
                    model: text("modelo_forte", &s.model),
                    effort: text("esforco_forte", &s.effort),
                }
            },
            tasks: tasks(&main),
            links: read_toml(&conf.join("links.toml"))?
                .get("ligacao")
                .and_then(|v| v.as_array())
                .into_iter()
                .flatten()
                .filter_map(|l| {
                    let fronts = l.get("frentes")?.as_array()?;
                    Some(Link {
                        fronts: fronts
                            .iter()
                            .filter_map(|f| f.as_str().map(crate::fronts::slug))
                            .collect(),
                        why: l
                            .get("porque")
                            .and_then(|w| w.as_str())
                            .unwrap_or_default()
                            .into(),
                    })
                })
                .collect(),
            cards: {
                let t = read_toml(&conf.join("cards.toml"))?;
                let s =
                    |k: &str, d: &str| t.get(k).and_then(|v| v.as_str()).unwrap_or(d).to_string();
                Cards {
                    create: s("criar", ""),
                    read: s("ler", ""),
                    reading: t
                        .get("leitura")
                        .and_then(|v| v.as_array())
                        .into_iter()
                        .flatten()
                        .filter_map(|v| v.as_str().map(String::from))
                        .collect(),
                    text_field: s("campo_texto", "body"),
                    link_label: s("rotulo", ""),
                }
            },
        })
    }

    /// A raiz das sessões do Claude Code que o leme lê (a memória ingere dela, o cérebro a lê):
    /// `LEME_SESSOES`, ou `<conta>/projects`. O benchmark a aponta para uma cópia congelada.
    pub fn sessions_root(&self) -> PathBuf {
        std::env::var_os("LEME_SESSOES")
            .filter(|v| !v.is_empty())
            .map_or_else(|| self.claude_dir.join("projects"), PathBuf::from)
    }

    /// A pasta real das sessões da conta: com `LEME_SESSOES` apontada para outra, o cérebro não a lê.
    pub fn real_sessions(&self) -> Option<PathBuf> {
        let real = self.claude_dir.join("projects");
        (self.sessions_root() != real).then_some(real)
    }

    /// A ingestão ao vivo da memória; `LEME_INGEST=0` a desliga e a memória fica congelada.
    pub fn ingest_live(&self) -> bool {
        std::env::var("LEME_INGEST").is_ok_and(|v| v == "0").not()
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

    /// As pastas que o cérebro lê: as do `repos.toml` que existem, a do próprio leme (a de onde o
    /// binário foi compilado) e as pastas extras das configurações (`extra_dirs`), cada uma se existe
    /// e não está dentro de outra.
    pub fn read_dirs(&self) -> Vec<PathBuf> {
        let mut dirs: Vec<PathBuf> = self
            .repos
            .iter()
            .map(|(_, p)| p.clone())
            .filter(|p| p.is_absolute() && p.is_dir())
            .collect();
        let leme = Path::new(env!("CARGO_MANIFEST_DIR")).to_path_buf();
        for d in std::iter::once(leme).chain(self.extra_dirs()) {
            if d.is_dir() && !dirs.iter().any(|x| d.starts_with(x)) {
                dirs.push(d);
            }
        }
        dirs
    }

    /// As pastas extras que o operador pôs nas configurações (`folders` do `app.toml`), as que
    /// existem. A casa dele, ou uma pasta acima dela, não entra: abriria tudo o que ele tem, e o token
    /// do `gh` (`~/.config/gh`) não tem nome de segredo.
    pub fn extra_dirs(&self) -> Vec<PathBuf> {
        let home = std::env::var_os("HOME").map_or_else(PathBuf::new, PathBuf::from);
        crate::settings::load(&self.conf_dir)
            .folders
            .iter()
            .map(|f| expand(f, &home))
            .filter(|p| p.is_absolute() && p.is_dir() && !home.starts_with(p))
            .collect()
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
