//! As configurações do app (o tema, o modo de leitura da conversa, a verificação ortográfica, as pastas
//! que o leme lê além dos repositórios, os sons, as notificações do sistema, o painel recolhido, os
//! tetos de custo da agenda e os limites das análises nas pastas dos repositórios), em
//! `app.toml` na pasta da configuração (`~/.config/leme`). Quem lê e grava é o núcleo: o app mostra a
//! tela de configurações e pede a troca (`In::Settings`), e a TUI pode ler o mesmo arquivo. Um campo
//! que falta vale o padrão; um arquivo que não se lê também, com o aviso no stderr.

use crate::Res;
use serde::{Deserialize, Serialize};
use std::io::Write;
use std::path::Path;

pub const FILE: &str = "app.toml";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export, export_to = crate::chat::PROTOCOL))]
#[serde(default)]
pub struct Settings {
    pub theme: Theme,
    /// As cores: o conjunto de valores das variáveis de `app/src/themes.css` (vale no claro e no escuro).
    pub palette: Palette,
    /// A disposição da tela: o Fio (o painel das tarefas à direita) ou a Doca (as tarefas em ladrilhos acima da
    /// caixa de mensagem e o painel numa gaveta). As cores valem nos dois.
    pub layout: Layout,
    pub reading: Reading,
    /// A verificação ortográfica da caixa de mensagem, e os idiomas dela (`pt-BR`, `en-US`…).
    pub spellcheck: bool,
    pub languages: Vec<String>,
    /// As pastas que o cérebro lê além das do `repos.toml` (`config::read_dirs`), como o operador as
    /// escreveu (`~/notas`). Os segredos continuam negados nelas.
    pub folders: Vec<String>,
    pub sounds: Sounds,
    pub voice: Voice,
    pub notifications: Notifications,
    /// O painel das tarefas recolhido numa faixa fina.
    pub panel_closed: bool,
    /// Os tetos de custo das ordens agendadas (`agenda.rs`).
    pub agenda: Agenda,
    /// O tempo parado, os tetos de custo e quantas sessões ficam vivas (`sessions.rs`).
    pub sessions: SessionLimits,
}

impl Default for Settings {
    fn default() -> Settings {
        Settings {
            theme: Theme::default(),
            palette: Palette::default(),
            layout: Layout::default(),
            reading: Reading::default(),
            spellcheck: true,
            languages: vec!["pt-BR".into(), "en-US".into()],
            folders: Vec::new(),
            sounds: Sounds::default(),
            voice: Voice::default(),
            notifications: Notifications::default(),
            panel_closed: false,
            agenda: Agenda::default(),
            sessions: SessionLimits::default(),
        }
    }
}

/// Quanto as pesquisas das ordens agendadas podem gastar, em dólares: cada vez que uma roda, e
/// todas somadas num dia. Passou do do dia, nenhuma roda mais até amanhã.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export, export_to = crate::chat::PROTOCOL))]
#[serde(default)]
pub struct Agenda {
    pub per_run_usd: f64,
    pub per_day_usd: f64,
}

impl Default for Agenda {
    fn default() -> Agenda {
        // ponytail: tetos fixos de partida; a medida da prova real (docs/medidas.md) diz se mudam.
        Agenda {
            per_run_usd: 0.3,
            per_day_usd: 3.0,
        }
    }
}

/// As sessões que o leme abre na pasta de um repositório (`sessions.rs`): parada há `idle_min`
/// minutos, a sessão para e fica para retomar; uma sessão não passa de `per_session_usd`, todas
/// somadas não passam de `per_day_usd` num dia, e no máximo `max_alive` ficam vivas ao mesmo tempo.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export, export_to = crate::chat::PROTOCOL))]
#[serde(default)]
pub struct SessionLimits {
    pub idle_min: u32,
    pub per_session_usd: f64,
    pub per_day_usd: f64,
    pub max_alive: u32,
}

impl Default for SessionLimits {
    fn default() -> SessionLimits {
        // ponytail: tetos de partida pela sessão de referência (três mensagens, ~US$ 4 no Opus); a
        // prova real do PR diz se mudam.
        SessionLimits {
            idle_min: 15,
            per_session_usd: 10.0,
            per_day_usd: 30.0,
            max_alive: 3,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export, export_to = crate::chat::PROTOCOL))]
#[serde(rename_all = "lowercase")]
pub enum Theme {
    #[default]
    Sistema,
    Claro,
    Escuro,
}

/// A disposição da tela (`app/src/doca.css` guarda a da Doca). Independe do tema de cor.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export, export_to = crate::chat::PROTOCOL))]
#[serde(rename_all = "lowercase")]
pub enum Layout {
    /// A conversa e, à direita, o painel das tarefas.
    #[default]
    Fio,
    /// A conversa inteira, as tarefas que rodam em ladrilhos acima da caixa de mensagem e o painel numa gaveta.
    Doca,
}

/// Os temas de cor. Um novo é uma linha aqui, outra em `app/src/themes.ts` e um bloco em `themes.css`.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export, export_to = crate::chat::PROTOCOL))]
#[serde(rename_all = "lowercase")]
pub enum Palette {
    /// As cores de sempre: papel quente, acento violeta.
    #[default]
    Papel,
    /// Cinza neutro, acento azul.
    Grafite,
    /// Fundo azul-esverdeado discreto, acento ciano.
    Petroleo,
}

/// Como a conversa anda quando chega coisa nova (a resposta que cresce palavra por palavra conta).
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export, export_to = crate::chat::PROTOCOL))]
#[serde(rename_all = "kebab-case")]
pub enum Reading {
    /// Segue o fim só se o operador já estava nele.
    #[default]
    NoFim,
    /// Vai sempre para o fim.
    Sempre,
    /// Nunca anda sozinha; um botão leva ao que chegou.
    NoLugar,
}

/// Os sons de quando algo acontece: o volume, de 0 a 1, e um som para cada acontecimento.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export, export_to = crate::chat::PROTOCOL))]
#[serde(default)]
pub struct Sounds {
    pub volume: f64,
    /// A resposta do leme terminou.
    pub reply: Sound,
    /// Uma tarefa (pesquisa ou trabalho) terminou.
    pub task: Sound,
    /// Algo precisa do operador: a pergunta de um trabalho, o cartão que espera o Enter.
    pub asks: Sound,
}

impl Default for Sounds {
    fn default() -> Sounds {
        Sounds {
            volume: 0.6,
            reply: Sound {
                on: true,
                tone: Tone::Gota,
            },
            task: Sound {
                on: false,
                tone: Tone::Sino,
            },
            asks: Sound {
                on: true,
                tone: Tone::Acorde,
            },
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export, export_to = crate::chat::PROTOCOL))]
pub struct Sound {
    pub on: bool,
    pub tone: Tone,
}

/// Os sons, que o app gera na hora (Web Audio), sem arquivo de som.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export, export_to = crate::chat::PROTOCOL))]
#[serde(rename_all = "lowercase")]
pub enum Tone {
    Gota,
    Sino,
    Bolha,
    Acorde,
}

/// As configurações de voz (leitura das respostas em voz alta e entrada por microfone), guardadas
/// em `app.toml`. `stt_auto_send` nasce desligado por segurança e nunca aprova cartões T2/T3.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export, export_to = crate::chat::PROTOCOL))]
#[serde(default)]
pub struct Voice {
    /// Ler respostas novas automaticamente em voz alta (nunca o histórico ao abrir).
    pub tts_auto: bool,
    /// Motor de leitura: `"sistema"` (Web Speech, 0 MB) ou `"local"` (Supertonic-3 / comando local).
    pub tts_engine: String,
    /// Nome da voz escolhida (vazio = automática em `pt-BR`, ou locutor `"0"`..`"9"` no motor local).
    pub tts_voice: String,
    /// Velocidade da leitura (`0.75` a `1.75`, padrão `1.0`).
    pub tts_rate: f32,
    /// Volume da leitura (`0.0` a `1.0`, padrão `1.0`).
    pub tts_volume: f32,
    /// Enviar a mensagem automaticamente depois de transcrever (padrão `false`).
    pub stt_auto_send: bool,
    /// Idioma da transcrição (`"pt"`, `"en"`, `"es"`, `"auto"`…; padrão `"pt"`).
    pub stt_lang: String,
}

impl Default for Voice {
    fn default() -> Voice {
        Voice {
            tts_auto: false,
            tts_engine: "sistema".into(),
            tts_voice: String::new(),
            tts_rate: 1.0,
            tts_volume: 1.0,
            stt_auto_send: false,
            stt_lang: "pt".into(),
        }
    }
}

/// A notificação do sistema de cada acontecimento que precisa do operador ou terminou. Quem decide
/// quando sai é o app, pelo que o núcleo já classificou, como os sons.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export, export_to = crate::chat::PROTOCOL))]
#[serde(default)]
pub struct Notifications {
    /// Um trabalho parou numa pergunta.
    pub question: bool,
    /// Um cartão espera o Enter.
    pub card: bool,
    /// Uma tarefa (pesquisa ou trabalho) terminou.
    pub task: bool,
    /// A agenda chama: a hora de um lembrete, ou uma ordem agendada que achou novidade.
    pub agenda: bool,
    /// Só com a janela fora de foco; com ela em foco, fica o som.
    pub unfocused_only: bool,
}

impl Default for Notifications {
    fn default() -> Notifications {
        Notifications {
            question: true,
            card: true,
            task: true,
            agenda: true,
            unfocused_only: true,
        }
    }
}

impl Settings {
    /// O volume fora de 0 a 1 vira o mais perto dele; um idioma só uma vez, e só com cara de código
    /// de idioma (quem confere se o dicionário existe é o app).
    fn checked(mut self) -> Settings {
        let v = self.sounds.volume;
        self.sounds.volume = if v.is_finite() {
            v.clamp(0.0, 1.0)
        } else {
            Sounds::default().volume
        };
        let vd = Voice::default();
        if !matches!(self.voice.tts_engine.as_str(), "sistema" | "local") {
            self.voice.tts_engine = vd.tts_engine;
        }
        self.voice.tts_voice = self.voice.tts_voice.trim().chars().take(120).collect();
        self.voice.tts_rate = if self.voice.tts_rate.is_finite() {
            self.voice.tts_rate.clamp(0.75, 1.75)
        } else {
            vd.tts_rate
        };
        self.voice.tts_volume = if self.voice.tts_volume.is_finite() {
            self.voice.tts_volume.clamp(0.0, 1.0)
        } else {
            vd.tts_volume
        };
        let lang = self.voice.stt_lang.trim();
        self.voice.stt_lang = if (2..=12).contains(&lang.len())
            && lang.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
        {
            lang.to_string()
        } else {
            vd.stt_lang
        };
        let money = |v: f64, max: f64, default: f64| {
            if v.is_finite() {
                v.clamp(0.0, max)
            } else {
                default
            }
        };
        let d = Agenda::default();
        self.agenda.per_run_usd = money(self.agenda.per_run_usd, 5.0, d.per_run_usd);
        self.agenda.per_day_usd = money(self.agenda.per_day_usd, 50.0, d.per_day_usd);
        let d = SessionLimits::default();
        let l = &mut self.sessions;
        l.per_session_usd = money(l.per_session_usd, 100.0, d.per_session_usd);
        l.per_day_usd = money(l.per_day_usd, 300.0, d.per_day_usd);
        l.idle_min = l.idle_min.clamp(1, 240);
        l.max_alive = l.max_alive.clamp(1, 10);
        let mut seen = std::collections::HashSet::new();
        self.languages.retain(|l| {
            (2..=12).contains(&l.len())
                && l.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
                && seen.insert(l.clone())
        });
        // Uma pasta uma vez, sem espaço nas pontas; a que não existe fica, e o leme só não a lê.
        let mut seen = std::collections::HashSet::new();
        self.folders = self
            .folders
            .iter()
            .map(|f| f.trim().trim_end_matches(['/', '\\']).to_string())
            .filter(|f| !f.is_empty() && seen.insert(f.clone()))
            .collect();
        self
    }
}

/// As configurações de `dir`. Um arquivo que não existe, ou que nem é TOML, vale o padrão. Um valor
/// que o app não entende (um tema que não existe, um arquivo de uma versão mais nova) vale o padrão
/// só dele, com o aviso no stderr: o resto do arquivo fica, e o próximo salvamento não o apaga.
pub fn load(dir: &Path) -> Settings {
    let path = dir.join(FILE);
    let Ok(text) = std::fs::read_to_string(&path) else {
        return Settings::default();
    };
    let file = match toml::from_str::<toml::Table>(&text) {
        Ok(t) => t,
        Err(e) => {
            eprintln!(
                "leme: {}: {e}; valem as configurações padrão",
                path.display()
            );
            return Settings::default();
        }
    };
    let mut base = toml::Table::try_from(Settings::default()).unwrap_or_default();
    let mut leaves = Vec::new();
    leaves_of(&file, &mut vec![], &mut leaves);
    for (at, value) in leaves {
        let Some((last, parents)) = at.split_last() else {
            continue;
        };
        let before = table_at(&mut base, parents).and_then(|t| t.insert(last.clone(), value));
        if base.clone().try_into::<Settings>().is_err() {
            eprintln!(
                "leme: {}: «{}» não vale; fica o padrão dele",
                path.display(),
                at.join(".")
            );
            if let Some(t) = table_at(&mut base, parents) {
                match before {
                    Some(v) => t.insert(last.clone(), v),
                    None => t.remove(last),
                };
            }
        }
    }
    base.try_into::<Settings>().unwrap_or_default().checked()
}

/// Cada valor do arquivo com o caminho dele (`sounds.task.tone`), entrando nas tabelas.
fn leaves_of(t: &toml::Table, at: &mut Vec<String>, out: &mut Vec<(Vec<String>, toml::Value)>) {
    for (key, value) in t {
        at.push(key.clone());
        match value {
            toml::Value::Table(inner) => leaves_of(inner, at, out),
            _ => out.push((at.clone(), value.clone())),
        }
        at.pop();
    }
}

/// A tabela do caminho, criando as que faltam; `None` se no caminho há algo que não é tabela.
fn table_at<'a>(root: &'a mut toml::Table, at: &[String]) -> Option<&'a mut toml::Table> {
    let mut t = root;
    for key in at {
        t = t
            .entry(key.clone())
            .or_insert_with(|| toml::Value::Table(toml::Table::new()))
            .as_table_mut()?;
    }
    Some(t)
}

/// Grava as configurações (0600, por um arquivo ao lado e um `rename`, para nunca ficar pela metade) e
/// devolve o que gravou.
pub fn save(dir: &Path, s: Settings) -> Res<Settings> {
    let s = s.checked();
    std::fs::create_dir_all(dir)?;
    let (path, tmp) = (dir.join(FILE), dir.join(format!("{FILE}.tmp")));
    let mut f = crate::platform::open_private(
        std::fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true),
        &tmp,
    )?;
    f.write_all(toml::to_string(&s)?.as_bytes())?;
    f.sync_all()?;
    std::fs::rename(&tmp, &path)?;
    Ok(s)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_old_file_without_the_palette_opens_as_today() {
        let dir = std::env::temp_dir().join(format!("leme-paleta-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(FILE), "theme = \"escuro\"\n").unwrap();
        let s = load(&dir);
        assert_eq!(
            (s.theme, s.palette, s.layout),
            (Theme::Escuro, Palette::Papel, Layout::Fio)
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_value_the_app_does_not_read_costs_only_itself() {
        let dir = std::env::temp_dir().join(format!("leme-valor-ruim-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join(FILE),
            "palette = \"azul\"\ntheme = \"escuro\"\nreading = \"nunca\"\nfolders = [\"~/notas\"]\n\
             languages = [\"es\"]\nfuturo = 1\n[sounds.task]\non = true\ntone = \"trombone\"\n\
             [agenda]\nper_day_usd = 7.0\n",
        )
        .unwrap();
        let s = load(&dir);
        assert_eq!((s.palette, s.reading), (Palette::Papel, Reading::NoFim));
        assert_eq!(s.theme, Theme::Escuro);
        assert_eq!(
            (s.folders.clone(), s.languages.clone()),
            (vec!["~/notas".into()], vec!["es".into()])
        );
        assert!(s.sounds.task.on, "o resto da seção do som fica");
        assert_eq!(s.sounds.task.tone, Sounds::default().task.tone);
        assert_eq!(s.agenda.per_day_usd, 7.0);
        // Salvar o que a tela mostra não apaga o resto do arquivo.
        let saved = save(&dir, s.clone()).unwrap();
        assert_eq!(load(&dir), saved);
        assert_eq!(saved.folders, ["~/notas"]);
        // Um arquivo que nem é TOML continua valendo o padrão.
        std::fs::write(dir.join(FILE), "= = =").unwrap();
        assert_eq!(load(&dir), Settings::default());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn settings_round_trip_and_fall_back_to_the_defaults() {
        let dir = std::env::temp_dir().join(format!("leme-ajustes-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        // Sem arquivo: o padrão, com «a resposta terminou» e «precisa de você» ligados.
        let d = load(&dir);
        assert_eq!(d, Settings::default());
        assert!(d.sounds.reply.on && d.sounds.asks.on && !d.sounds.task.on);
        // As notificações: os três casos ligados, só com a janela fora de foco.
        let n = &d.notifications;
        assert!(n.question && n.card && n.task && n.agenda && n.unfocused_only);
        assert!(d.spellcheck);
        assert_eq!(d.languages, ["pt-BR", "en-US"]);
        assert_eq!(d.reading, Reading::NoFim);
        assert_eq!(d.voice, Voice::default());
        assert!(!d.voice.tts_auto && !d.voice.stt_auto_send && d.voice.stt_lang == "pt");
        assert_eq!((d.palette, d.layout), (Palette::Papel, Layout::Fio));
        assert!(d.folders.is_empty());

        let mut s = d.clone();
        s.theme = Theme::Escuro;
        s.palette = Palette::Petroleo;
        s.layout = Layout::Doca;
        s.reading = Reading::NoLugar;
        s.sounds.volume = 3.0;
        s.sounds.task.tone = Tone::Bolha;
        s.voice = Voice {
            tts_auto: true,
            tts_engine: "desconhecido".into(),
            tts_voice: "  Maria  ".into(),
            tts_rate: 4.0,
            tts_volume: -0.5,
            stt_auto_send: true,
            stt_lang: "../bad".into(),
        };
        s.panel_closed = true;
        s.notifications.card = false;
        s.notifications.unfocused_only = false;
        s.agenda.per_run_usd = 99.0;
        s.agenda.per_day_usd = -1.0;
        s.sessions = SessionLimits {
            idle_min: 0,
            per_session_usd: f64::NAN,
            per_day_usd: 1000.0,
            max_alive: 50,
        };
        s.languages = vec!["en-US".into(), "../x".into(), "en-US".into(), "es".into()];
        s.folders = vec![
            " ~/notas/ ".into(),
            "~/notas".into(),
            "".into(),
            "/srv/kb".into(),
        ];
        let saved = save(&dir, s).unwrap();
        assert_eq!(
            saved.folders,
            ["~/notas", "/srv/kb"],
            "uma pasta uma vez, sem a barra do fim"
        );
        assert_eq!(saved.sounds.volume, 1.0, "o volume fica entre 0 e 1");
        assert_eq!(
            saved.voice,
            Voice {
                tts_auto: true,
                tts_engine: "sistema".into(),
                tts_voice: "Maria".into(),
                tts_rate: 1.75,
                tts_volume: 0.0,
                stt_auto_send: true,
                stt_lang: "pt".into(),
            }
        );
        assert_eq!(saved.languages, ["en-US", "es"]);
        assert_eq!(
            (saved.agenda.per_run_usd, saved.agenda.per_day_usd),
            (5.0, 0.0)
        );
        // As sessões: o tempo parado e o máximo de vivas ficam nos limites, e o teto sem número
        // volta ao padrão.
        assert_eq!(
            saved.sessions,
            SessionLimits {
                idle_min: 1,
                per_session_usd: 10.0,
                per_day_usd: 300.0,
                max_alive: 10
            }
        );
        assert_eq!(load(&dir), saved);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(dir.join(FILE))
                .unwrap()
                .permissions()
                .mode();
            assert_eq!(mode & 0o777, 0o600);
        }

        // Um campo que falta vale o padrão; um arquivo que não se lê, tudo padrão.
        std::fs::write(dir.join(FILE), "reading = \"sempre\"\n").unwrap();
        let partial = load(&dir);
        assert_eq!(partial.reading, Reading::Sempre);
        assert_eq!(partial.sounds, Sounds::default());
        assert_eq!(partial.notifications, Notifications::default());
        // Uma notificação desligada à mão vale; as outras ficam no padrão.
        std::fs::write(dir.join(FILE), "[notifications]\ntask = false\n").unwrap();
        let one = load(&dir).notifications;
        assert!(!one.task && one.question && one.card && one.unfocused_only);
        std::fs::write(dir.join(FILE), "reading = \"de lado\"\n").unwrap();
        assert_eq!(load(&dir), Settings::default());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
