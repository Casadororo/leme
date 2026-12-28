//! O que é de quem usa: `~/.config/leme/` (config, entidades, repositórios) e `~/.local/share/leme/`.

use crate::Res;
use crate::entities::Extractor;
use crate::platform;
use crate::recall::Rank;
use std::ops::Not;
use std::path::{Path, PathBuf};

/// O CLI que o núcleo dirige (`backend = "claude" | "agy"` no `config.toml`, ou `LEME_BACKEND`).
/// Claude Code é o padrão para manter 100% de retrocompatibilidade.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Backend {
    #[default]
    Claude,
    Agy,
}

impl Backend {
    pub fn parse(s: &str) -> Result<Backend, String> {
        match s.trim().to_ascii_lowercase().as_str() {
            "" | "claude" => Ok(Backend::Claude),
            "agy" => Ok(Backend::Agy),
            other => Err(format!(
                "backend desconhecido «{other}» (use \"claude\" ou \"agy\")"
            )),
        }
    }
}

/// O modelo e o esforço de cada tipo de tarefa, por decisão do operador em 22/12 (`docs/medidas.md`,
/// seção 6): o agente que o leme sobe e o trabalhador de pesquisa usam o do tipo dele.
/// `[tarefas.<tipo>]` no `config.toml` troca um (`modelo`, `esforco`); o operador força outro no
/// pedido. Nenhum padrão do Claude é Haiku nem esforço baixo.
pub const TASKS: [(&str, &str, &str); 4] = [
    ("entender", "sonnet", "high"),
    ("planejar", "opus", "xhigh"),
    ("implementar", "sonnet", "high"),
    ("revisar", "opus", "high"),
];

/// O que entra no lugar do Haiku que o Claude Code escolheria sozinho (`brain::claude_at`). É o nome
/// inteiro, e não o apelido `sonnet`, porque a documentação (model-config) exige: «Each value must be
/// a full model name». Saiu um Sonnet novo, é só esta linha.
pub const SMALL_MODEL: &str = "claude-sonnet-5-6";

/// O teto da pesquisa complexa quando o `config.toml` não escreve `teto_fundo_usd`: o dobro da mais
/// cara medida no Opus xhigh, US$ 2,97 (22/12, `docs/medidas.md`, seção 6).
const COMPLEX_CAP_USD: f64 = 6.0;

/// O modelo e o esforço da sessão única.
const SESSION: (&str, &str) = ("sonnet", "high");

/// Os padrões de tarefa quando `backend = "agy"` (modelos Gemini do `agy models`).
pub const AGY_TASKS: [(&str, &str, &str); 4] = [
    ("entender", "gemini-4-hydrogen-high", "high"),
    ("planejar", "gemini-4-hydrogen-high", "high"),
    ("implementar", "gemini-4-neon-high", "high"),
    ("revisar", "gemini-4-hydrogen-high", "high"),
];

/// Modelo padrão da frente quando `backend = "agy"` (equilíbrio entre qualidade e velocidade,
/// análogo ao Sonnet no Claude Code).
pub const AGY_MODEL: &str = "gemini-4-carbon-medium";
pub const AGY_EFFORT: &str = "medium";
pub const AGY_STRONG_MODEL: &str = "gemini-4-neon-high";
pub const AGY_DEEP_MODEL: &str = "gemini-4-hydrogen-high";
pub const AGY_FAST_MODEL: &str = "gemini-4-hydrogen-low";

/// Resolve aliases amigáveis de modelo para o backend ativo (no `agy`, aceita tanto os apelidos
/// curtos quanto qualquer ID completo retornado por `agy models`, e também traduz nomes de padrão
/// do Claude caso um cartão de frente antigo os cite).
pub fn resolve_model(backend: Backend, model: &str) -> String {
    let m = model.trim();
    match backend {
        Backend::Claude => m.to_string(),
        Backend::Agy => match m.to_ascii_lowercase().as_str() {
            "neon" | "opus" => AGY_STRONG_MODEL.into(),
            "carbon" | "sonnet" => AGY_MODEL.into(),
            "hydrogen" | "haiku" => AGY_DEEP_MODEL.into(),
            "helium" => "gemini-helium-high".into(),
            _ => m.to_string(),
        },
    }
}

/// O piso da recência: com 0 (a fórmula pura) o recall@5 da avaliação foi 27%; com 0,9, 73%.
pub const FLOOR: f64 = 0.9;

#[derive(Clone)]
pub struct Config {
    /// O CLI que o leme dirige (`claude` ou `agy`).
    pub backend: Backend,
    /// A conta do Claude Code de onde vêm o histórico e os transcripts.
    pub claude_dir: PathBuf,
    /// A pasta do `agy` de onde vêm os transcripts (`~/.gemini/antigravity-cli`).
    pub agy_dir: PathBuf,
    /// `agy_dir` foi definido explicitamente no `config.toml` (permite ingerir transcripts do `agy`
    /// mesmo com `backend = "claude"` sem vazar a pasta da máquina nos testes).
    pub agy_dir_set: bool,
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
    /// As ferramentas que mexem num card que existe (`mover`, `comentar`, `decidir`). Sem nenhuma, a ação
    /// não aparece para o modelo.
    pub move_to: String,
    pub comment: String,
    pub decide: String,
    /// Os argumentos delas (`campo_card`, `campo_coluna`, `campo_comentario`, `campo_decisao`) e o que a
    /// decisão leva (`valor_aprovar`, `valor_recusar`).
    pub card_field: String,
    pub column_field: String,
    pub comment_field: String,
    pub decision_field: String,
    pub approve: String,
    pub reject: String,
    pub move_value: String,
    pub note_field: String,
    /// Onde o `ler` diz que o card espera uma pessoa, e para onde vão o aprovar e o recusar (JSON pointer).
    pub waits: String,
    pub approve_to: String,
    pub send_back_to: String,
    /// Os campos que o `ler` devolve: o título, a coluna e a decisão (`le_titulo`, `le_coluna`, `le_decisao`).
    pub read_title: String,
    pub read_column: String,
    pub read_decision: String,
}

/// O modelo, o esforço e o teto de custo por chamada do trabalhador de pesquisa (`modelo_fundo`,
/// `esforco_fundo`, `teto_fundo_usd`).
#[derive(Clone)]
pub struct Deep {
    pub model: String,
    pub effort: String,
    pub cap_usd: f64,
    /// O `cap_usd` da pesquisa marcada como complexa (`Config::for_research`).
    pub complex_cap_usd: f64,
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
            effort: "xhigh".into(),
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
            complex_cap_usd: COMPLEX_CAP_USD,
        }
    }
}

pub fn expand(p: &str, home: &Path) -> PathBuf {
    match p.strip_prefix('~') {
        Some(r) if r.is_empty() || r.starts_with(['/', '\\']) => {
            home.join(r.trim_start_matches(['/', '\\']))
        }
        _ => PathBuf::from(p),
    }
}

/// A tabela de tarefas (`TASKS` ou `AGY_TASKS`) com o que o `[tarefas.<tipo>]` do `config.toml`
/// troca.
fn tasks(main: &toml::Table, backend: Backend) -> Vec<(String, String, String)> {
    let base = match backend {
        Backend::Claude => &TASKS,
        Backend::Agy => &AGY_TASKS,
    };
    let t = main.get("tarefas").and_then(|v| v.as_table());
    base.iter()
        .map(|(kind, model, effort)| {
            let k = t.and_then(|t| t.get(*kind)).and_then(|v| v.as_table());
            let s = |key: &str, d: &str| {
                k.and_then(|k| k.get(key))
                    .and_then(|v| v.as_str())
                    .unwrap_or(d)
                    .to_string()
            };
            (
                kind.to_string(),
                resolve_model(backend, &s("modelo", model)),
                s("esforco", effort),
            )
        })
        .collect()
}

pub fn read_toml(path: &Path) -> Res<toml::Table> {
    match std::fs::read_to_string(path) {
        Ok(s) => Ok(s.parse().map_err(|e| format!("{}: {e}", path.display()))?),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(toml::Table::new()),
        Err(e) => Err(format!("{}: {e}", path.display()).into()),
    }
}

impl Config {
    /// O modelo leve usado em trabalhadores rápidos (título de pesquisa, resumo, Slack, cards): o
    /// trabalho muito simples.
    pub fn fast_model(&self) -> &'static str {
        match self.backend {
            Backend::Claude => "sonnet",
            Backend::Agy => AGY_FAST_MODEL,
        }
    }

    /// O esforço que acompanha o `fast_model`.
    pub fn fast_effort(&self) -> &'static str {
        match self.backend {
            Backend::Claude => "medium",
            Backend::Agy => "low",
        }
    }

    /// O modelo e o esforço de um trabalho ou de uma pesquisa que a sessão marcou como complexo: os
    /// do turno difícil (`modelo_forte`, `esforco_forte`). No `agy` a marca não vale.
    pub fn complex(&self) -> Option<(&str, &str)> {
        (self.backend == Backend::Claude)
            .then_some((self.strong.model.as_str(), self.strong.effort.as_str()))
    }

    /// A configuração com que uma pesquisa roda: marcada como complexa, o trabalhador vai no
    /// `complex` e no teto dela (`Deep::complex_cap_usd`).
    pub fn for_research(&self, complex: bool) -> Config {
        let mut cfg = self.clone();
        if let Some((model, effort)) = self.complex().filter(|_| complex) {
            (cfg.deep.model, cfg.deep.effort) = (model.into(), effort.into());
            cfg.deep.cap_usd = cfg.deep.complex_cap_usd;
        }
        // O Opus que o operador pôs em «Entender» gasta como o da complexa.
        if crate::rules::model(self, "entender")
            .0
            .is_some_and(|m| m.contains("opus"))
        {
            cfg.deep.cap_usd = cfg.deep.complex_cap_usd;
        }
        cfg
    }

    /// Resolve o nome de um modelo para o backend configurado.
    pub fn resolve_model(&self, model: &str) -> String {
        resolve_model(self.backend, model)
    }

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
        let home = platform::home_dir().ok_or("HOME sem valor")?;
        let conf = std::env::var_os("LEME_CONFIG").map_or(home.join(".config/leme"), PathBuf::from);
        let data_dir =
            std::env::var_os("LEME_DATA").map_or(home.join(".local/share/leme"), PathBuf::from);
        Config::load_in(conf, data_dir)
    }

    fn load_in(conf: PathBuf, data_dir: PathBuf) -> Res<Config> {
        let home = platform::home_dir().ok_or("HOME sem valor")?;
        let main = read_toml(&conf.join("config.toml"))?;
        let backend_raw = std::env::var("LEME_BACKEND")
            .ok()
            .filter(|s| !s.trim().is_empty())
            .or_else(|| {
                main.get("backend")
                    .and_then(|v| v.as_str())
                    .map(String::from)
            })
            .unwrap_or_default();
        let backend = Backend::parse(&backend_raw)?;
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
        let session_key = |k: &str| match (backend, k) {
            (Backend::Claude, "modelo") => "modelo_sessao",
            (Backend::Claude, _) => "esforco_sessao",
            (Backend::Agy, "modelo") => "modelo_sessao_agy",
            (Backend::Agy, _) => "esforco_sessao_agy",
        };
        let (def_model, def_effort, def_deep_model, def_strong_model, def_strong_effort) =
            match backend {
                Backend::Claude => (SESSION.0, SESSION.1, TASKS[0].1, "opus", "xhigh"),
                Backend::Agy => (
                    AGY_MODEL,
                    AGY_EFFORT,
                    AGY_DEEP_MODEL,
                    AGY_STRONG_MODEL,
                    "high",
                ),
            };
        Ok(Config {
            backend,
            claude_dir: main
                .get("config_dir")
                .and_then(|v| v.as_str())
                .map_or(home.join(".claude"), |s| expand(s, &home)),
            agy_dir: main
                .get("agy_dir")
                .and_then(|v| v.as_str())
                .map_or(home.join(".gemini/antigravity-cli"), |s| expand(s, &home)),
            agy_dir_set: main.get("agy_dir").and_then(|v| v.as_str()).is_some(),
            data_dir,
            conf_dir: conf.clone(),
            rank: Rank {
                s_days: num("s_dias").unwrap_or(14.0),
                floor: num("piso_recencia").unwrap_or(FLOOR),
            },
            tz_hours: num("fuso_horas").map_or_else(platform::tz_hours, |h| h as i64),
            repos,
            extractor,
            // A sessão única: `modelo_sessao` e `esforco_sessao` (no `agy`, com o sufixo `_agy`),
            // chaves próprias para o `modelo`/`esforco` de um `config.toml` antigo não baixarem o
            // esforço dela. O `pensar_fundo` sobe para o modelo forte só no turno difícil.
            model: resolve_model(backend, &text(session_key("modelo"), def_model)),
            effort: text(session_key("esforco"), def_effort),
            deep: {
                let d = Deep::default();
                Deep {
                    model: resolve_model(backend, &text("modelo_fundo", def_deep_model)),
                    effort: text("esforco_fundo", &d.effort),
                    cap_usd: num("teto_fundo_usd").unwrap_or(d.cap_usd),
                    complex_cap_usd: num("teto_fundo_usd").unwrap_or(d.complex_cap_usd),
                }
            },
            strong: Strong {
                model: resolve_model(backend, &text("modelo_forte", def_strong_model)),
                effort: text("esforco_forte", def_strong_effort),
            },
            tasks: tasks(&main, backend),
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
                    move_to: s("mover", ""),
                    comment: s("comentar", ""),
                    decide: s("decidir", ""),
                    card_field: s("campo_card", "card_id"),
                    column_field: s("campo_coluna", "column"),
                    comment_field: s("campo_comentario", "body"),
                    decision_field: s("campo_decisao", "decision"),
                    approve: s("valor_aprovar", "approve"),
                    reject: s("valor_recusar", "send_back"),
                    move_value: s("valor_mover", "move"),
                    note_field: s("campo_nota", "note"),
                    waits: s("le_espera", "/decision_request"),
                    approve_to: s("le_aprova", "/decision_request/decisions/approve_to"),
                    send_back_to: s("le_recusa", "/decision_request/decisions/send_back_to"),
                    read_title: s("le_titulo", "title"),
                    read_column: s("le_coluna", "column"),
                    read_decision: s("le_decisao", "decision"),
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

    /// A ingestão ao vivo da memória; `LEME_INGEST=0` a desliga e a memória fica congelada.
    pub fn ingest_live(&self) -> bool {
        std::env::var("LEME_INGEST").is_ok_and(|v| v == "0").not()
    }

    /// Cria a pasta de dados com permissão 0700.
    pub fn ensure_data_dir(&self) -> Res<()> {
        platform::create_dir_private(&self.data_dir.join("log"))?;
        platform::set_dir_private(&self.data_dir)?;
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
        let home = platform::home_dir().unwrap_or_default();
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
    use super::*;
    use std::path::Path;

    #[test]
    fn expands_home() {
        let h = Path::new("/home/x");
        assert_eq!(expand("~/.claude", h), Path::new("/home/x/.claude"));
        assert_eq!(expand(r"~\.claude", h), Path::new("/home/x/.claude"));
        assert_eq!(expand("~", h), Path::new("/home/x"));
        assert_eq!(expand("/abs", h), Path::new("/abs"));
        assert_eq!(expand("~outro/a", h), Path::new("~outro/a"));
    }

    #[test]
    fn parses_backend_and_resolves_agy_models() {
        assert_eq!(Backend::parse("").unwrap(), Backend::Claude);
        assert_eq!(Backend::parse("claude").unwrap(), Backend::Claude);
        assert_eq!(Backend::parse("AGY").unwrap(), Backend::Agy);
        assert!(Backend::parse("outro").is_err());

        assert_eq!(resolve_model(Backend::Claude, "sonnet"), "sonnet");
        assert_eq!(resolve_model(Backend::Agy, "neon"), "gemini-4-neon-high");
        assert_eq!(
            resolve_model(Backend::Agy, "carbon"),
            "gemini-4-carbon-medium"
        );
        assert_eq!(
            resolve_model(Backend::Agy, "hydrogen"),
            "gemini-4-hydrogen-high"
        );
        assert_eq!(resolve_model(Backend::Agy, "helium"), "gemini-helium-high");
        assert_eq!(
            resolve_model(Backend::Agy, "gemini-4-hydrogen-low"),
            "gemini-4-hydrogen-low"
        );
        assert_eq!(
            resolve_model(Backend::Agy, "sonnet"),
            "gemini-4-carbon-medium"
        );
        assert_eq!(resolve_model(Backend::Agy, "opus"), "gemini-4-neon-high");
        assert_eq!(
            resolve_model(Backend::Agy, "haiku"),
            "gemini-4-hydrogen-high"
        );
    }

    /// Decisão do operador (22/12): Haiku só quando ele o escreve, e nenhum padrão em esforço baixo.
    #[test]
    fn no_claude_default_is_haiku_or_low_effort() {
        let mut cfg = crate::fronts::tests::config("modelos-padrao");
        cfg.backend = Backend::Claude;
        let (strong, deep) = (Strong::default(), Deep::default());
        let mut all: Vec<(&str, &str, &str)> = TASKS.to_vec();
        all.extend([
            ("sessão", SESSION.0, SESSION.1),
            ("forte", &strong.model, &strong.effort),
            ("pesquisa", &deep.model, &deep.effort),
            ("leve", cfg.fast_model(), cfg.fast_effort()),
        ]);
        let slack = crate::slack::kind(&cfg);
        let (card, reader) = (crate::cards::kind(&cfg), crate::cards::reader(&cfg));
        all.extend([
            ("slack", slack.model, slack.effort),
            ("card", card.model, card.effort),
            ("leitor de cards", reader.model, reader.effort),
        ]);
        for (who, model, effort) in all {
            assert!(!model.contains("haiku"), "{who}: {model}");
            assert_ne!(effort, "low", "{who}");
        }
    }

    /// O que o `config.toml` não escreve depende do backend; o que ele escreve vale.
    #[test]
    fn defaults_by_backend_and_a_written_cap_wins() {
        let dir = std::env::temp_dir().join(format!("leme-config-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let load = |toml: &str| {
            std::fs::write(dir.join("config.toml"), toml).unwrap();
            Config::load_in(dir.clone(), dir.clone()).unwrap()
        };
        let claude = load("");
        assert_eq!(claude.strong.effort, "xhigh");
        assert_eq!(claude.for_research(true).deep.cap_usd, 6.0);
        assert_eq!(claude.for_research(false).deep.cap_usd, 1.0);
        assert_eq!(load("backend = \"agy\"\n").strong.effort, "high");
        let written = load("teto_fundo_usd = 2.0\n");
        assert_eq!(written.for_research(true).deep.cap_usd, 2.0);
        assert_eq!(written.for_research(false).deep.cap_usd, 2.0);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_complex_job_runs_on_the_strong_model() {
        let mut cfg = crate::fronts::tests::config("modelos-complexo");
        cfg.backend = Backend::Claude;
        assert_eq!(cfg.complex(), Some(("opus", "xhigh")));
        let deep = |c: Config| (c.deep.model, c.deep.effort);
        assert_eq!(
            deep(cfg.for_research(true)),
            ("opus".to_string(), "xhigh".to_string())
        );
        assert_eq!(
            deep(cfg.for_research(false)),
            ("sonnet".to_string(), "high".to_string())
        );
        // O teto acompanha: com o de sempre, a complexa parava no meio.
        assert_eq!(cfg.for_research(true).deep.cap_usd, 6.0);
        assert_eq!(cfg.for_research(false).deep.cap_usd, 1.0);
        cfg.backend = Backend::Agy;
        assert_eq!(cfg.complex(), None);
    }

    #[test]
    fn tasks_table_uses_agy_defaults_and_overrides() {
        let t: toml::Table = "[tarefas.implementar]\nmodelo = \"helium\"\nesforco = \"xhigh\"\n"
            .parse()
            .unwrap();
        let rows = tasks(&t, Backend::Agy);
        assert!(
            rows.iter()
                .any(|(k, m, e)| k == "entender" && m == "gemini-4-hydrogen-high" && e == "high")
        );
        assert!(
            rows.iter()
                .any(|(k, m, e)| k == "implementar" && m == "gemini-helium-high" && e == "xhigh")
        );
    }
}
