//! Entrada e saída de áudio no núcleo (`STT` e `TTS` offline, Windows e Linux, zero crates extras).
//!
//! O motor neural local usa a biblioteca oficial `k2-fsa/sherpa-onnx` v2.0.4 (Apache-2.0) carregada
//! sob demanda em tempo de execução (`LoadLibraryExW` no Windows, `dlopen` no Linux), a partir de
//! `~/.local/share/leme/modelos/`:
//! - **STT:** Parakeet TDT 0.6B v3 int8 (CC-BY-4.0), 25 línguas da Europa, que ele reconhece sozinho.
//! - **TTS:** Supertonic-3 int8 (MIT, 44,1 kHz, português nativo sem `espeak-ng`).
//!
//! Com carregamento preguiçoso, o núcleo mantém 0 MB de RAM extra parado, compila 100% offline e
//! sem aumentar o binário nem o `Cargo.lock` (`.claude/rules/dependencias.md`). Também aceita
//! comandos locais configurados pelo operador em `[voz]` no `config.toml` (`comando_stt` e
//! `comando_tts`), sem shell.
//!
//! Arquivos temporários de áudio (quando usados por comandos locais) são criados com `0600` em
//! `data_dir/tmp/` e apagados imediatamente ao sair do escopo (`TempAudio`). Gravações de voz nunca
//! ficam no disco.

use crate::config::Config;
use crate::{platform, redact};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Mutex;
use std::time::Duration;

/// Limite máximo de um WAV recebido para transcrição (15 MB ≈ 8 min a 16 kHz mono 16-bit).
pub const MAX_WAV_BYTES: usize = 15 * 1024 * 1024;
/// Limite de caracteres de um pedido ao `comando_tts`: o texto maior é quebrado em trechos.
pub const MAX_TTS_CHARS: usize = 4_000;
/// Trecho da voz neural: curto, para o primeiro áudio sair logo e o «Parar» valer entre um e outro.
pub const NEURAL_CHUNK_CHARS: usize = 300;
/// O ditado longo vai ao motor em trechos: a memória e o tempo dele crescem com o tamanho do áudio.
const STT_CHUNK_SAMPLES: usize = 28 * 16_000;
/// Onde procurar a pausa em que cortar o ditado: os últimos 8 s de cada trecho.
const STT_CUT_SEARCH: usize = 8 * 16_000;
/// Limite do texto inteiro de um pedido de leitura. Acima disso a leitura diz que não lê, em vez de
/// cortar em silêncio.
pub const MAX_TTS_TOTAL_CHARS: usize = 40_000;
/// Versão fixada do runtime compartilhado `k2-fsa/sherpa-onnx` (Apache-2.0).
pub const SHERPA_VERSION: &str = "2.0.4";

const PARAKEET_URL: &str = "https://github.com/k2-fsa/sherpa-onnx/releases/download/asr-models/sherpa-onnx-nemo-parakeet-tdt-0.6b-v3-int8.tar.bz2";
const SUPERTONIC_URL: &str = "https://github.com/k2-fsa/sherpa-onnx/releases/download/tts-models/sherpa-onnx-supertonic-3-tts-int8-2026-05-11.tar.bz2";
/// SHA-256 de cada arquivo baixado, fixado aqui: o que não bate é apagado e nunca é extraído nem
/// carregado (`.claude/rules/dependencias.md`). Tirados de baixar uma vez cada arquivo das URLs acima.
const PARAKEET_SHA256: &str = "a2bc508667e1016024d4a335627c1f3d866a0b9e70a2279fed299b18e756e3d1";
const SUPERTONIC_SHA256: &str = "82fa96f91c4ef8abaae3a14a3f4153facf88bed821d1f7331cec2700f432c427";
/// Tamanho de cada arquivo, em bytes: o total do download, dito antes de ele começar e na barra.
const PARAKEET_BYTES: u32 = 488_251_891;
const SUPERTONIC_BYTES: u32 = 128_774_318;
const SUPERTONIC_DIR: &str = "sherpa-onnx-supertonic-3-tts-int8-2026-05-11";
const PARAKEET_DIR: &str = "sherpa-onnx-nemo-parakeet-tdt-0.6b-v3-int8";

/// O estado dos motores locais de voz, enviado à tela (Configurações › Voz) para mostrar se já
/// estão prontos, baixando ou o que falta instalar.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export, export_to = crate::chat::PROTOCOL))]
pub struct VoiceStatus {
    /// Motor local de transcrição (STT) pronto para uso.
    pub stt_ready: bool,
    /// Motor neural local de leitura (TTS) pronto para uso.
    pub tts_local_ready: bool,
    /// Descrição curta do motor STT (ex.: `"Parakeet v3 (offline)"`, `"comando local"`, `"não instalado"`).
    pub stt_engine: String,
    /// Descrição curta do motor TTS local (ex.: `"Supertonic-3 pt-BR (offline)"`, `"comando local"`, `"não instalado"`).
    pub tts_local_engine: String,
    /// Se o download do runtime/modelos está rodando agora.
    pub downloading: bool,
    /// Etapa atual do download ou erro/aviso, com o detalhe técnico (terminal e log).
    #[serde(default)]
    pub message: Option<String>,
    /// Baixado o arquivo da vez, o download está conferindo e extraindo.
    #[serde(default)]
    pub installing: bool,
    /// Bytes já baixados do download em andamento.
    #[serde(default)]
    pub done: u32,
    /// Bytes do download em andamento; parado, o que falta baixar.
    #[serde(default)]
    pub total: u32,
    /// Por que o último download falhou, em português simples (é o que a tela mostra).
    #[serde(default)]
    pub error: Option<String>,
}

/// O download em andamento (ou a falha do último) de uma pasta de modelos, neste processo.
#[derive(Clone, Default)]
struct Live {
    downloading: bool,
    installing: bool,
    done: u32,
    total: u32,
    error: Option<String>,
    /// O leme está fechando: o `curl` ou o `tar` da vez morre.
    stop: bool,
}

static LIVE: Mutex<BTreeMap<PathBuf, Live>> = Mutex::new(BTreeMap::new());

fn live(base: &Path) -> Live {
    let map = LIVE.lock().unwrap_or_else(|e| e.into_inner());
    map.get(base).cloned().unwrap_or_default()
}

fn set_live(base: &Path, change: impl FnOnce(&mut Live)) {
    let mut map = LIVE.lock().unwrap_or_else(|e| e.into_inner());
    change(map.entry(base.to_path_buf()).or_default());
}

/// Ao fechar o leme: o download em andamento para (o `curl` não fica baixando sozinho). O que estava
/// pela metade continua na pasta de trabalho, que não conta como instalado e é apagada no próximo.
pub fn stop_downloads() {
    for l in LIVE.lock().unwrap_or_else(|e| e.into_inner()).values_mut() {
        l.stop = true;
    }
    for _ in 0..40 {
        let map = LIVE.lock().unwrap_or_else(|e| e.into_inner());
        if !map.values().any(|l| l.downloading) {
            break;
        }
        drop(map);
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// O demo só vale dentro da pasta dele: com `LEME_DEMO` sobrando no ambiente, o `leme voz baixar`
/// baixa de verdade, e nunca grava um motor de mentira na pasta real.
fn is_demo(dir: &Path) -> bool {
    std::env::var_os("LEME_DEMO").is_some_and(|demo| inside(dir, Path::new(&demo)))
}

fn inside(dir: &Path, root: &Path) -> bool {
    matches!((dir.canonicalize(), root.canonicalize()), (Ok(d), Ok(r)) if d.starts_with(&r))
}

pub fn models_dir(cfg: &Config) -> PathBuf {
    cfg.data_dir.join("modelos")
}

fn runtime_lib_dir(base: &Path) -> Option<PathBuf> {
    let direct = base.join("runtime");
    if find_c_api_lib(&direct).is_some() {
        return Some(direct);
    }
    let direct_lib = direct.join("lib");
    if find_c_api_lib(&direct_lib).is_some() {
        return Some(direct_lib);
    }
    // Pastas extraídas com o nome do arquivo tar (ex.: `sherpa-onnx-v2.0.4-win-x64-.../lib`).
    for root in [direct, base.to_path_buf()] {
        for dir in std::fs::read_dir(&root).into_iter().flatten().flatten() {
            let p = dir.path();
            for cand in [p.join("lib"), p] {
                if find_c_api_lib(&cand).is_some() {
                    return Some(cand);
                }
            }
        }
    }
    None
}

fn find_c_api_lib(dir: &Path) -> Option<PathBuf> {
    #[cfg(windows)]
    let name = "sherpa-onnx-c-api.dll";
    #[cfg(target_os = "linux")]
    let name = "libsherpa-onnx-c-api.so";
    #[cfg(not(any(windows, target_os = "linux")))]
    let name = "libsherpa-onnx-c-api.dylib";
    let p = dir.join(name);
    p.is_file().then_some(p)
}

fn find_parakeet(base: &Path) -> Option<PathBuf> {
    let own = base.join("parakeet");
    [own.join(PARAKEET_DIR), own].into_iter().find(|dir| {
        [
            "encoder.int8.onnx",
            "decoder.int8.onnx",
            "joiner.int8.onnx",
            "tokens.txt",
            "bpe.vocab",
        ]
        .iter()
        .all(|f| dir.join(f).is_file())
    })
}

fn find_supertonic(base: &Path) -> Option<PathBuf> {
    let candidates = [
        base.join("supertonic"),
        base.join("supertonic").join(SUPERTONIC_DIR),
        base.join(SUPERTONIC_DIR),
    ];
    candidates.into_iter().find(|dir| {
        dir.join("duration_predictor.int8.onnx").is_file()
            && dir.join("text_encoder.int8.onnx").is_file()
            && dir.join("vector_estimator.int8.onnx").is_file()
            && dir.join("vocoder.int8.onnx").is_file()
            && dir.join("tts.json").is_file()
            && dir.join("unicode_indexer.bin").is_file()
            && dir.join("voice.bin").is_file()
    })
}

/// Comandos locais configurados pelo operador em `[voz]` no `config.toml` (sem shell, no mesmo
/// padrão de `[[verificar]]` em `verify.rs`).
#[derive(Default, Clone, Debug, PartialEq)]
struct VoiceCommands {
    stt: Vec<String>,
    tts: Vec<String>,
}

fn voice_commands(cfg: &Config) -> VoiceCommands {
    let home = platform::home_dir();
    let Ok(t) = std::fs::read_to_string(cfg.conf_dir.join("config.toml"))
        .map_err(|e| e.to_string())
        .and_then(|s| s.parse::<toml::Table>().map_err(|e| e.to_string()))
    else {
        return VoiceCommands::default();
    };
    let Some(voz) = t.get("voz").and_then(|v| v.as_table()) else {
        return VoiceCommands::default();
    };
    let read_cmd = |key: &str| -> Vec<String> {
        voz.get(key)
            .and_then(|v| v.as_array())
            .into_iter()
            .flatten()
            .filter_map(|x| x.as_str())
            .map(|a| {
                home.as_deref().map_or_else(
                    || a.to_string(),
                    |h| crate::config::expand(a, h).to_string_lossy().into_owned(),
                )
            })
            .collect()
    };
    VoiceCommands {
        stt: read_cmd("comando_stt"),
        tts: read_cmd("comando_tts"),
    }
}

/// Estado atual dos motores locais de voz, lido do disco na hora: o que o terminal instalou com o
/// app aberto conta, e a pasta apagada também.
pub fn status(cfg: &Config) -> VoiceStatus {
    let cmds = voice_commands(cfg);
    let base = models_dir(cfg);
    let has_rt = runtime_lib_dir(&base).is_some();
    let (stt_ready, stt_engine) = if !cmds.stt.is_empty() {
        (true, "comando local".into())
    } else if has_rt && find_parakeet(&base).is_some() {
        (true, "Parakeet v3 (offline)".into())
    } else {
        (false, "não instalado".into())
    };
    let (tts_local_ready, tts_local_engine) = if !cmds.tts.is_empty() {
        (true, "comando local".into())
    } else if has_rt && find_supertonic(&base).is_some() {
        (true, "Supertonic-3 pt-BR (offline)".into())
    } else {
        (false, "não instalado".into())
    };
    let now = live(&base);
    let total = if now.downloading {
        now.total
    } else {
        missing(&base).iter().map(|p| p.bytes).sum()
    };
    VoiceStatus {
        stt_ready,
        tts_local_ready,
        stt_engine,
        tts_local_engine,
        downloading: now.downloading,
        message: None,
        installing: now.installing,
        done: now.done,
        total,
        error: now.error.filter(|_| !(stt_ready && tts_local_ready)),
    }
}

/// Termos do dia a dia de quem trabalha com código, que se dizem em inglês no meio do português.
const JARGON: [&str; 30] = [
    "pull request",
    "PR",
    "merge",
    "commit",
    "branch",
    "develop",
    "deploy",
    "rollback",
    "review",
    "draft",
    "board",
    "card",
    "endpoint",
    "webhook",
    "build",
    "rebuild",
    "refresh",
    "benchmark",
    "backend",
    "frontend",
    "worktree",
    "bug",
    "hotfix",
    "release",
    "script",
    "token",
    "Slack",
    "GitHub",
    "Claude",
    "Docker",
];

/// O que o motor deve esperar ouvir: os termos comuns e os nomes que o leme conhece (repositórios, quadros…), como se
/// falam. Um só nome que ele não saiba soletrar faria ele largar a lista inteira: fica de fora o que tem outra letra,
/// e também a frase longa, que ninguém diz por inteiro.
pub fn spoken_names(known: impl IntoIterator<Item = String>) -> Vec<String> {
    let spoken = |name: String| {
        let name = name.rsplit('/').next().unwrap_or_default();
        let words: Vec<&str> = name
            .split(|c: char| c.is_whitespace() || "-_.".contains(c))
            .filter(|w| !w.is_empty())
            .collect();
        let name = words.join(" ");
        let latin = |c: char| {
            c == ' '
                || c.is_ascii_alphanumeric()
                || "áàâãéêíóôõúüç".contains(c.to_lowercase().next().unwrap_or(c))
        };
        (words.len() <= 3 && name.chars().count() > 2 && name.chars().all(latin)).then_some(name)
    };
    let mut out: Vec<String> = JARGON.map(String::from).into();
    for name in known.into_iter().filter_map(spoken) {
        if !out.contains(&name) {
            out.push(name);
        }
    }
    out.truncate(150);
    out
}

/// O motor só recebe os nomes por arquivo. Sem ele, transcreve do mesmo jeito.
fn names_file(cfg: &Config, names: &[String]) -> Option<TempAudio> {
    TempAudio::create(cfg, "nomes", names.join("\n").as_bytes()).ok()
}

/// A gravação começou ou foi cancelada: o motor de transcrição fica pronto enquanto a pessoa fala.
pub fn warm(cfg: &Config, names: Vec<String>, on: bool) {
    if !is_demo(&cfg.data_dir) && voice_commands(cfg).stt.is_empty() && status(cfg).stt_ready {
        sherpa::warm(cfg, names, on);
    }
}

/// Transcreve um áudio WAV em base64. Devolve `(texto, erro)`.
/// O texto é sempre redigido contra segredos (`redact::redact`). `names`: ver `warm`. `lang` só vale para o
/// `comando_stt`: o motor do leme reconhece a língua sozinho.
pub fn transcribe(
    cfg: &Config,
    wav_b64: &str,
    lang: Option<&str>,
    names: &[String],
) -> (String, Option<String>) {
    // Base64 aumenta ~4/3: bloqueia antes de decodificar se passar do limite.
    if wav_b64.len() > (MAX_WAV_BYTES / 3 + 4) * 4 {
        return (
            String::new(),
            Some("áudio grande demais (máximo 15 MB)".into()),
        );
    }
    let wav = match base64_decode(wav_b64) {
        Ok(b) => b,
        Err(e) => return (String::new(), Some(format!("áudio inválido: {e}"))),
    };
    if wav.len() > MAX_WAV_BYTES {
        return (
            String::new(),
            Some("áudio grande demais (máximo 15 MB)".into()),
        );
    }
    let (sr, samples) = match parse_wav(&wav) {
        Ok(v) => v,
        Err(e) => return (String::new(), Some(format!("WAV inválido: {e}"))),
    };
    let lang = clean_lang(lang.unwrap_or("pt"));
    // Sem fala, nenhum motor é chamado: o do operador pode inventar frases a partir de silêncio e de ruído.
    // Texto vazio, sem erro, é o «não ouvi fala» da tela, que não envia nada.
    let pcm16k = resample_linear(&samples, sr, 16_000);
    if speech_regions(&pcm16k).is_empty() {
        return (String::new(), None);
    }
    if is_demo(&cfg.data_dir) {
        let text = std::env::var("LEME_DEMO_TRANSCRIPT")
            .ok()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| "qual é o estado do PR do frete?".into());
        return (redact::redact(text.trim()).into_owned(), None);
    }
    let cmds = voice_commands(cfg);
    if !cmds.stt.is_empty() {
        return match run_stt_cmd(cfg, &cmds.stt, &wav, &lang) {
            Ok(text) => {
                // O que o motor do operador devolve volta como veio; só some quando não há fala.
                let text = text.trim();
                let text = if is_only_sound_notes(text) { "" } else { text };
                (redact::redact(text).into_owned(), None)
            }
            Err(e) => (String::new(), Some(e)),
        };
    }
    let names = names_file(cfg, names);
    match sherpa::transcribe(&models_dir(cfg), &pcm16k, names.as_ref().map(|f| &*f.path)) {
        Ok(text) => (redact::redact(text.trim()).into_owned(), None),
        Err(e) => (String::new(), Some(e)),
    }
}

/// Sintetiza fala com o motor local (`[voz] comando_tts` ou `sherpa-onnx` Supertonic-3), trecho a
/// trecho: cada WAV (base64) vai a `out` assim que fica pronto, com `true` enquanto há mais por vir.
/// `alive` falso (um pedido mais novo ou o «Parar») desiste antes do próximo trecho. Acima de
/// `MAX_TTS_TOTAL_CHARS` devolve o erro, sem ler um pedaço.
pub fn speak(
    cfg: &Config,
    text: &str,
    voice: Option<&str>,
    rate: Option<f32>,
    alive: impl Fn() -> bool,
    out: impl FnMut(String, bool),
) -> Result<(), String> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return Err("texto vazio".into());
    }
    let total = trimmed.chars().count();
    if total > MAX_TTS_TOTAL_CHARS {
        return Err(format!(
            "texto longo demais para ler em voz alta ({total} caracteres; o máximo é {MAX_TTS_TOTAL_CHARS})"
        ));
    }
    let speed = rate
        .filter(|v| v.is_finite())
        .map_or(1.0, |v| v.clamp(0.75, 1.75));
    let sid = voice
        .and_then(|v| v.trim().parse::<i32>().ok())
        .map_or(0, |n| n.clamp(0, 9));
    if is_demo(&cfg.data_dir) {
        let chunks = split_chunks(trimmed, NEURAL_CHUNK_CHARS);
        return speak_chunks(&chunks, alive, |_| Ok(synth_demo_wav()), out);
    }
    let cmds = voice_commands(cfg);
    if !cmds.tts.is_empty() {
        // Os bytes do comando vão como ele gravou (float, 24 bits…): quem toca é que decodifica.
        let chunks = split_chunks(trimmed, MAX_TTS_CHARS);
        let synth = |chunk: &str| run_tts_cmd(cfg, &cmds.tts, chunk);
        return speak_chunks(&chunks, alive, synth, out);
    }
    // Uma síntese neural por vez: cliques seguidos não carregam o modelo em paralelo, e quem ficou
    // velho na fila desiste sem carregar nada.
    static ONE: Mutex<()> = Mutex::new(());
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    if !alive() {
        return Ok(());
    }
    let chunks = split_chunks(trimmed, NEURAL_CHUNK_CHARS);
    sherpa::speak(&models_dir(cfg), sid, speed, |synth| {
        let wav = |chunk: &str| synth(chunk).map(|(samples, sr)| encode_wav(&samples, sr));
        speak_chunks(&chunks, alive, wav, out)
    })
}

fn speak_chunks(
    chunks: &[&str],
    alive: impl Fn() -> bool,
    mut synth: impl FnMut(&str) -> Result<Vec<u8>, String>,
    mut out: impl FnMut(String, bool),
) -> Result<(), String> {
    for (i, chunk) in chunks.iter().enumerate() {
        if !alive() {
            break;
        }
        let wav = synth(chunk)?;
        if !alive() {
            break;
        }
        out(base64_encode(&wav), i + 1 < chunks.len());
    }
    Ok(())
}

/// Quebra o texto em trechos de até `max` caracteres, de preferência no fim de um parágrafo, de uma
/// frase ou de uma palavra; nada se perde.
fn split_chunks(s: &str, max: usize) -> Vec<&str> {
    let mut out = Vec::new();
    let mut rest = s.trim();
    while !rest.is_empty() {
        let Some((end, _)) = rest.char_indices().nth(max) else {
            out.push(rest);
            break;
        };
        let head = &rest[..end];
        let cut = ["\n\n", "\n", ". ", "! ", "? ", " "]
            .iter()
            .find_map(|sep| head.rfind(sep).map(|i| i + sep.len()))
            .filter(|&i| i > 0)
            .unwrap_or(end);
        out.push(rest[..cut].trim_end());
        rest = rest[cut..].trim_start();
    }
    out.retain(|c| !c.is_empty());
    out
}

/// Onde há fala num áudio a 16 kHz. Um quadro de 30 ms tem som se passa do chiado do próprio áudio
/// (ou de -70 dBFS, numa sala muda); som com menos de 2 s entre si é o mesmo trecho, com 1 s de
/// folga nas pontas; um trecho sem 120 ms seguidos acima de -64 dBFS é estalo ou resto de ruído, e um
/// de volume quase sempre igual é só ruído. Silêncio longo e ruído constante ficam de fora. Os limites são folgados de propósito: melhor
/// sobrar silêncio do que engolir uma voz baixa.
/// ponytail: mede volume, não reconhece voz (um barulho irregular e alto passa); o passo seguinte
/// é o VAD do sherpa-onnx, que pede mais um modelo baixado.
fn speech_regions(pcm16k: &[f32]) -> Vec<std::ops::Range<usize>> {
    const FRAME: usize = 480;
    const MIN_LEVEL: f32 = 0.0003;
    const VOICE_LEVEL: f32 = 0.0006;
    const RUN: usize = 4;
    const GAP: usize = 2 * 16_000 / FRAME;
    const PAD: usize = 16_000;
    const FLAT_FROM: usize = 12_000 / FRAME;
    let level: Vec<f32> = pcm16k
        .chunks(FRAME)
        .map(|f| (f.iter().map(|s| s * s).sum::<f32>() / f.len() as f32).sqrt())
        .collect();
    let mut sorted = level.clone();
    sorted.sort_by(f32::total_cmp);
    // O chiado é o que há nos 10% mais quietos; o volume alto, o do 5º quadro mais forte.
    let floor = sorted.get(sorted.len() / 10).copied().unwrap_or(0.0);
    let loud = sorted
        .get(sorted.len().saturating_sub(5))
        .copied()
        .unwrap_or(0.0);
    let threshold = (loud * 0.3).clamp(floor * 1.6, floor * 2.5).max(MIN_LEVEL);

    // (primeiro quadro, último, maior sequência de quadros com som)
    let mut found: Vec<(usize, usize, usize)> = Vec::new();
    let mut run = 0;
    for (i, &rms) in level.iter().enumerate() {
        if rms <= threshold {
            run = 0;
            continue;
        }
        // Só os quadros em nível de voz contam para a sequência; os fracos esticam o trecho.
        run = if rms > VOICE_LEVEL { run + 1 } else { 0 };
        match found.last_mut() {
            Some((_, last, best)) if i - *last <= GAP => {
                *last = i;
                *best = (*best).max(run);
            }
            _ => found.push((i, i, run)),
        }
    }
    found
        .into_iter()
        .filter(|&(_, _, best)| best >= RUN)
        // Um trecho plano por dentro é só ruído: o que abre depois de um microfone mudo passa do
        // limite, mas não varia como a fala. Medido: ruído grave (de ventilador) chega a 1,9 vez o
        // seu quadro baixo. Só quando o limite veio do silêncio: com o chiado medido no próprio
        // áudio, ele já separou o ruído, e o que sobra pode ser uma fala de volume igual («não,
        // não, não»). E só a partir de 0,75 s: numa palavra curta e fraca, o que passa também varia
        // pouco.
        .filter(|&(first, last, _)| {
            if floor > MIN_LEVEL || last - first < FLAT_FROM {
                return true;
            }
            let mut own: Vec<f32> = level[first..=last]
                .iter()
                .copied()
                .filter(|&v| v > MIN_LEVEL)
                .collect();
            own.sort_by(f32::total_cmp);
            own.last()
                .is_some_and(|&top| top > own[own.len() / 10] * 2.0)
        })
        .map(|(first, last, _)| {
            (first * FRAME).saturating_sub(PAD)..((last + 1) * FRAME + PAD).min(pcm16k.len())
        })
        .collect()
}

/// Tira do texto as anotações de som do motor («[Música]», «[SOM DE FUNDO]», «♪», um «(risos)»
/// sozinho): não são fala, e o envio automático as mandaria.
fn without_sound_notes(text: &str) -> String {
    let mut plain = String::new();
    let mut rest = text;
    while let Some(open) = rest.find('[') {
        plain.push_str(&rest[..open]);
        plain.push(' ');
        // O que o modelo abre e não fecha («[conversão») vai até o fim.
        rest = rest[open..]
            .find(']')
            .map_or("", |len| &rest[open + len + 1..]);
    }
    plain.push_str(rest);
    let plain = plain.replace(['♪', '♫'], " ");
    // Entre parênteses ou asteriscos só é anotação quando não sobra mais nada no trecho.
    let mut left = plain.trim();
    while let Some(after) = [('(', ')'), ('*', '*')].iter().find_map(|&(open, close)| {
        left.strip_prefix(open)?
            .split_once(close)
            .map(|(_, after)| after.trim_start())
    }) {
        left = after;
    }
    if left.chars().any(char::is_alphanumeric) {
        plain.split_whitespace().collect::<Vec<_>>().join(" ")
    } else {
        String::new()
    }
}

/// Se o texto é só anotação de som, sem fala: cada par de colchetes, parênteses ou asteriscos traz
/// uma palavra de som, e fora deles não sobra letra nem número. Vale para a saída do `comando_stt`,
/// onde «[o anexo]» ou «(ver anexo)» podem ser o que a pessoa ditou.
fn is_only_sound_notes(text: &str) -> bool {
    const SOUNDS: &str = " música musica music som sons ruído ruídos barulho riso risos risada \
        risadas aplauso aplausos silêncio silencio silence suspiro tosse inaudível blank_audio \
        applause laughter noise ";
    let mut rest = text;
    loop {
        rest = rest.trim_start_matches(|c: char| !c.is_alphanumeric() && !"[(*".contains(c));
        let close = match rest.chars().next() {
            None => return true,
            Some('[') => ']',
            Some('(') => ')',
            Some('*') => '*',
            Some(_) => return false,
        };
        let Some((inside, after)) = rest[1..].split_once(close) else {
            return false;
        };
        let is_sound = inside
            .to_lowercase()
            .split(|c: char| !c.is_alphanumeric() && c != '_')
            .any(|word| !word.is_empty() && SOUNDS.contains(&format!(" {word} ")));
        if !is_sound {
            return false;
        }
        rest = after;
    }
}

/// Parte o áudio a 16 kHz em trechos de até `STT_CHUNK_SAMPLES`, cortando no ponto mais silencioso
/// (200 ms) do fim de cada um, para não partir uma palavra ao meio. Nada se perde.
fn split_at_silence(pcm16k: &[f32]) -> Vec<&[f32]> {
    const WINDOW: usize = 3_200;
    let mut out = Vec::new();
    let mut rest = pcm16k;
    while rest.len() > STT_CHUNK_SAMPLES {
        let energy = |at: usize| rest[at..at + WINDOW].iter().map(|s| s * s).sum::<f32>();
        let cut = (STT_CHUNK_SAMPLES - STT_CUT_SEARCH..=STT_CHUNK_SAMPLES - WINDOW)
            .step_by(320)
            .min_by(|&a, &b| energy(a).total_cmp(&energy(b)))
            .map_or(STT_CHUNK_SAMPLES, |at| at + WINDOW / 2);
        let (head, tail) = rest.split_at(cut);
        out.push(head);
        rest = tail;
    }
    out.push(rest);
    out
}

/// Transcreve a fala do ditado inteiro, na ordem. Cada trecho de fala vai sozinho ao `engine` (o
/// maior que o limite dele, em pedaços).
fn transcribe_in_chunks(
    pcm16k: &[f32],
    mut engine: impl FnMut(&[f32]) -> Result<String, String>,
) -> Result<String, String> {
    let mut said = Vec::new();
    for region in speech_regions(pcm16k) {
        for chunk in split_at_silence(&pcm16k[region]) {
            let text = without_sound_notes(&engine(chunk)?);
            if !text.is_empty() {
                said.push(text);
            }
        }
    }
    // O que os modelos escrevem sobre um ruído curto; o custo é não poder ditar só isso.
    const HUMS: [&str; 9] = ["a", "ah", "oh", "uh", "hm", "hmm", "mm", "mhm", "yeah"];
    let text = said.join(" ");
    let hum = |w: &str| {
        HUMS.contains(
            &w.trim_matches(|c: char| !c.is_alphanumeric())
                .to_lowercase()
                .as_str(),
        )
    };
    Ok(if text.split_whitespace().all(hum) {
        String::new()
    } else {
        text
    })
}

/// Um arquivo que falta baixar.
struct Part {
    sub: &'static str,
    label: &'static str,
    url: String,
    sha256: &'static str,
    bytes: u32,
}

/// O que falta na pasta de modelos, na ordem em que se baixa.
fn missing(base: &Path) -> Vec<Part> {
    let mut out = Vec::new();
    if runtime_lib_dir(base).is_none()
        && let Some((url, sha256, bytes)) = runtime_archive()
    {
        out.push(Part {
            sub: "runtime",
            label: "motor sherpa-onnx",
            url,
            sha256,
            bytes,
        });
    }
    if find_parakeet(base).is_none() {
        out.push(Part {
            sub: "parakeet",
            label: "modelo de transcrição Parakeet v3",
            url: PARAKEET_URL.into(),
            sha256: PARAKEET_SHA256,
            bytes: PARAKEET_BYTES,
        });
    }
    if find_supertonic(base).is_none() {
        out.push(Part {
            sub: "supertonic",
            label: "voz neural Supertonic-3 pt-BR",
            url: SUPERTONIC_URL.into(),
            sha256: SUPERTONIC_SHA256,
            bytes: SUPERTONIC_BYTES,
        });
    }
    out
}

/// Uma falha do download: o que a tela diz e o detalhe para o terminal.
#[derive(Debug)]
struct Fail {
    plain: &'static str,
    detail: String,
}

impl Fail {
    fn new(plain: &'static str, detail: impl ToString) -> Fail {
        Fail {
            plain,
            detail: detail.to_string(),
        }
    }
}

const NO_DISK: &str = "não consegui gravar os arquivos; confira se há espaço livre no disco";

/// Baixa sob demanda o runtime oficial `k2-fsa/sherpa-onnx` v2.0.4 e os modelos offline (Parakeet
/// v3 int8 para STT + Supertonic-3 int8 pt-BR para TTS) em `data_dir/modelos/`. `progress` recebe
/// o estado a cada passo e, enquanto baixa, algumas vezes por segundo.
pub fn download_models(cfg: &Config, mut progress: impl FnMut(VoiceStatus)) -> VoiceStatus {
    let base = models_dir(cfg);
    // A falha de antes de começar: não é de um download, então não fica guardada.
    let refuse = |plain: &str, detail: String, progress: &mut dyn FnMut(VoiceStatus)| {
        let mut s = status(cfg);
        s.error = Some(plain.into());
        s.message = Some(detail);
        progress(s.clone());
        s
    };
    if let Err(e) = platform::create_dir_private(&base) {
        let detail = format!("não criei a pasta de modelos: {e}");
        return refuse(NO_DISK, detail, &mut progress);
    }
    // Trava de arquivo, que vale entre processos (o app e o `leme voz baixar`); solta ao sair.
    let _lock = match lock_models(&base) {
        Ok(lock) => lock,
        // É o download deste processo, que já conta o andamento: nada a acrescentar.
        Err(_) if live(&base).downloading => {
            let s = status(cfg);
            progress(s.clone());
            return s;
        }
        Err(message) => {
            let plain = "já há um download em andamento (no terminal ou em outra janela); espere ele terminar";
            return refuse(plain, message, &mut progress);
        }
    };
    remove_leftovers(&base);
    let parts = missing(&base);
    if runtime_lib_dir(&base).is_none() && runtime_archive().is_none() {
        let detail = "arquitetura sem binário pré-compilado do sherpa-onnx".into();
        let plain = "o motor de voz não existe para o tipo de processador deste computador";
        return refuse(plain, detail, &mut progress);
    }
    let emit = |msg: String, progress: &mut dyn FnMut(VoiceStatus)| {
        let mut s = status(cfg);
        s.message = Some(msg);
        progress(s);
    };
    set_live(&base, |l| {
        *l = Live {
            downloading: true,
            total: parts.iter().map(|p| p.bytes).sum(),
            ..Live::default()
        }
    });
    let mut before = 0u32;
    for (i, part) in parts.iter().enumerate() {
        let label = part.label;
        let size = part.bytes.div_ceil(1_000_000);
        let msg = format!("baixando {label} (~{size} MB)…");
        set_live(&base, |l| l.installing = false);
        emit(msg.clone(), &mut progress);
        let staging = base.join(format!(".{}.tmp-{}", part.sub, std::process::id()));
        // A tela diz «Baixando» até o último arquivo: «Instalando» aparece uma vez só.
        let last = i + 1 == parts.len();
        let result = get(&base, part, &staging, |got, downloaded| {
            set_live(&base, |l| {
                l.done = before + got.min(part.bytes);
                l.installing = downloaded && last;
            });
            let msg = if downloaded {
                format!("instalando {label}…")
            } else {
                msg.clone()
            };
            emit(msg, &mut progress);
        });
        if let Err(fail) = result {
            set_live(&base, |l| {
                l.downloading = false;
                l.installing = false;
                l.error = Some(fail.plain.into());
            });
            let mut s = status(cfg);
            s.message = Some(format!("falha ao baixar {label}: {}", fail.detail));
            progress(s.clone());
            return s;
        }
        before += part.bytes;
    }
    set_live(&base, |l| *l = Live::default());
    let mut done = status(cfg);
    done.message = Some("motores de voz prontos".into());
    progress(done.clone());
    done
}

/// Garante que só um download de modelos rode por vez na pasta.
fn lock_models(base: &Path) -> Result<std::fs::File, String> {
    let fail = |e: std::io::Error| format!("não travei a pasta de modelos: {e}");
    let file = std::fs::File::options()
        .create(true)
        .truncate(false)
        .write(true)
        .open(base.join(".lock"))
        .map_err(fail)?;
    match file.try_lock() {
        Ok(()) => Ok(file),
        Err(std::fs::TryLockError::WouldBlock) => Err(
            "já há um download em andamento (no app ou no terminal); espere ele terminar".into(),
        ),
        Err(std::fs::TryLockError::Error(e)) => Err(fail(e)),
    }
}

/// Apaga as pastas `.<nome>.tmp-<pid>` de um download interrompido (até ~500 MB cada), e só elas:
/// o que mais houver na pasta é do operador. Só com a trava na mão: sem ela, podem ser de um
/// download em andamento.
fn remove_leftovers(base: &Path) {
    for entry in std::fs::read_dir(base).into_iter().flatten().flatten() {
        let name = entry.file_name();
        let name = name.to_string_lossy();
        let ours = [".runtime.tmp-", ".parakeet.tmp-", ".supertonic.tmp-"]
            .iter()
            .any(|prefix| {
                name.strip_prefix(prefix)
                    .is_some_and(|pid| !pid.is_empty() && pid.bytes().all(|b| b.is_ascii_digit()))
            });
        if ours {
            let _ = std::fs::remove_dir_all(entry.path());
        }
    }
}

/// A URL do runtime desta plataforma, o SHA-256 fixado dele e o tamanho.
fn runtime_archive() -> Option<(String, &'static str, u32)> {
    let (name, sha, bytes) = match (std::env::consts::OS, std::env::consts::ARCH) {
        ("windows", "x86_64") => (
            format!("sherpa-onnx-v{SHERPA_VERSION}-win-x64-shared-MT-Release-lib.tar.bz2"),
            "895a0160132486804490370626028fc97eac9c2fa3fcf6284b838ebbe4d15050",
            8_720_908,
        ),
        ("windows", "aarch64") => (
            format!("sherpa-onnx-v{SHERPA_VERSION}-win-arm64-shared-MT-Release-lib.tar.bz2"),
            "e8da283ed187faa322fe2037822e1cb91f37a78d83e31adb1d1961b8ab52a528",
            8_283_983,
        ),
        ("linux", "x86_64") => (
            format!("sherpa-onnx-v{SHERPA_VERSION}-linux-x64-shared-lib.tar.bz2"),
            "aa6c181dc00285bb56ad0c9d7dcce77e536d44e265f96cb87da29cc8761ab242",
            10_803_890,
        ),
        ("linux", "aarch64") => (
            format!("sherpa-onnx-v{SHERPA_VERSION}-linux-aarch64-shared-cpu-lib.tar.bz2"),
            "1d2aa0aa974438cca101bb7cbf54995bf305ac0f6992d058f2b3fe29b5c2008c",
            13_572_156,
        ),
        _ => return None,
    };
    Some((
        format!("https://github.com/k2-fsa/sherpa-onnx/releases/download/v{SHERPA_VERSION}/{name}"),
        sha,
        bytes,
    ))
}

/// SHA-256 (FIPS 180-4) de um arquivo, em hexadecimal minúsculo, lido aos poucos. Sem crate: é o
/// que confere o que se baixa antes de extrair (`.claude/rules/dependencias.md`).
fn sha256_file(path: &Path) -> std::io::Result<String> {
    use std::io::Read;
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4,
        0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe,
        0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f,
        0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7,
        0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc,
        0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b,
        0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116,
        0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7,
        0xc67178f2,
    ];
    let mut h: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
        0x5be0cd19,
    ];
    let block = |h: &mut [u32; 8], b: &[u8; 64]| {
        let mut w = [0u32; 64];
        for (i, c) in b.as_chunks::<4>().0.iter().enumerate() {
            w[i] = u32::from_be_bytes(*c);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }
        let mut v = *h;
        for i in 0..64 {
            let s1 = v[4].rotate_right(6) ^ v[4].rotate_right(11) ^ v[4].rotate_right(25);
            let ch = (v[4] & v[5]) ^ (!v[4] & v[6]);
            let t1 = v[7]
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(K[i])
                .wrapping_add(w[i]);
            let s0 = v[0].rotate_right(2) ^ v[0].rotate_right(13) ^ v[0].rotate_right(22);
            let maj = (v[0] & v[1]) ^ (v[0] & v[2]) ^ (v[1] & v[2]);
            let t2 = s0.wrapping_add(maj);
            v = [
                t1.wrapping_add(t2),
                v[0],
                v[1],
                v[2],
                v[3].wrapping_add(t1),
                v[4],
                v[5],
                v[6],
            ];
        }
        for (a, b) in h.iter_mut().zip(v) {
            *a = a.wrapping_add(b);
        }
    };
    let mut f = std::fs::File::open(path)?;
    let mut buf = vec![0u8; 1 << 20];
    let mut tail: Vec<u8> = Vec::new();
    let mut len: u64 = 0;
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        len += n as u64;
        tail.extend_from_slice(&buf[..n]);
        let whole = tail.len() / 64 * 64;
        for b in tail[..whole].as_chunks::<64>().0 {
            block(&mut h, b);
        }
        tail.drain(..whole);
    }
    tail.push(0x80);
    while tail.len() % 64 != 56 {
        tail.push(0);
    }
    tail.extend_from_slice(&(len * 8).to_be_bytes());
    for b in tail.as_chunks::<64>().0 {
        block(&mut h, b);
    }
    Ok(h.iter().map(|x| format!("{x:08x}")).collect())
}

/// Roda o `curl` ou o `tar` até o fim, chamando `tick` enquanto isso; o leme fechando o mata.
fn run(
    base: &Path,
    cmd: &mut std::process::Command,
    mut tick: impl FnMut(),
) -> std::io::Result<std::process::Output> {
    platform::detach(cmd);
    let mut child = cmd
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()?;
    while child.try_wait()?.is_none() {
        if live(base).stop {
            let _ = child.kill();
        }
        tick();
        std::thread::sleep(Duration::from_millis(200));
    }
    child.wait_with_output()
}

fn said(out: &std::process::Output) -> String {
    format!(
        "({}) {}",
        out.status,
        String::from_utf8_lossy(&out.stderr).trim()
    )
}

/// O motivo de cada saída do `curl` (`man curl`), sem jargão.
fn curl_reason(code: Option<i32>) -> &'static str {
    match code {
        Some(5..=7) => "não consegui falar com o servidor; confira a internet",
        Some(18 | 28 | 52 | 55 | 56 | 92) => {
            "a conexão caiu no meio do download; confira a internet"
        }
        Some(22) => "o servidor recusou o download; tente de novo daqui a pouco",
        Some(23) => NO_DISK,
        Some(35 | 60) => "a conexão segura com o servidor falhou; a rede pode estar interceptando",
        _ => "o download não terminou; confira a internet",
    }
}

/// Baixa um arquivo para a pasta de trabalho e o instala. `tick` recebe os bytes já no disco e se o
/// download já acabou. Deu errado em qualquer ponto, a pasta de trabalho é apagada aqui, e só aqui.
fn get(
    base: &Path,
    part: &Part,
    staging: &Path,
    mut tick: impl FnMut(u32, bool),
) -> Result<(), Fail> {
    fetch(base, part, staging, |got| tick(got, false))
        .and_then(|()| {
            tick(part.bytes, true);
            install(base, part, staging)
        })
        .inspect_err(|_| {
            let _ = std::fs::remove_dir_all(staging);
        })
}

/// Baixa o arquivo para a pasta de trabalho, que não conta como instalado.
fn fetch(base: &Path, part: &Part, staging: &Path, mut tick: impl FnMut(u32)) -> Result<(), Fail> {
    platform::create_dir_private(staging).map_err(|e| Fail::new(NO_DISK, e))?;
    if is_demo(base) {
        return demo::fetch(part, tick);
    }
    let archive = staging.join("archive.tar.bz2");
    let curl = if cfg!(windows) { "curl.exe" } else { "curl" };
    let mut dl = platform::program(curl);
    // Uma conexão parada por um minuto é falha, não uma barra que nunca anda.
    dl.args(["-fsSL", "--connect-timeout", "30"])
        .args(["--speed-limit", "1", "--speed-time", "60", "-o"])
        .arg(&archive)
        .arg(&part.url);
    let out = run(base, &mut dl, || {
        let got = std::fs::metadata(&archive).map_or(0, |m| m.len());
        tick(u32::try_from(got).unwrap_or(u32::MAX));
    })
    .map_err(|e| {
        Fail::new(
            "falta o programa curl neste computador",
            format!("{curl}: {e}"),
        )
    })?;
    if !out.status.success() {
        let detail = format!("download falhou {}", said(&out));
        return Err(Fail::new(curl_reason(out.status.code()), detail));
    }
    Ok(())
}

/// Instala o que o `fetch` deixou na pasta de trabalho.
fn install(base: &Path, part: &Part, staging: &Path) -> Result<(), Fail> {
    if is_demo(base) {
        let _ = std::fs::remove_dir_all(staging);
        return demo::install(base, part);
    }
    let archive = staging.join("archive.tar.bz2");
    install_archive(base, part.sub, staging, &archive, part.sha256)?;
    if part.sub == "parakeet" {
        // O modelo de antes, que o leme baixou e não usa mais: 154 MB em disco.
        let old = base.join("whisper");
        let _ = std::fs::remove_dir_all(old.join("sherpa-onnx-whisper-base"));
        // Só sai vazia: o que mais houver nela é do operador.
        let _ = std::fs::remove_dir(old);
    }
    Ok(())
}

/// Confere o SHA-256 do arquivo baixado e só então o extrai e instala em `base/<sub>`. Hash
/// diferente: apaga o baixado e devolve o erro, sem extrair nada (e, portanto, sem carregar nada).
/// O que já está em `base/<sub>` e não vem no arquivo fica.
fn install_archive(
    base: &Path,
    sub: &str,
    staging: &Path,
    archive: &Path,
    sha256: &str,
) -> Result<(), Fail> {
    let got = sha256_file(archive)
        .map_err(|e| Fail::new(NO_DISK, format!("não consegui ler o arquivo baixado: {e}")))?;
    if !got.eq_ignore_ascii_case(sha256) {
        let _ = std::fs::remove_file(archive);
        return Err(Fail::new(
            "o arquivo baixado não é o esperado; apaguei e não instalei nada",
            format!(
                "o arquivo baixado não é o esperado (SHA-256 {got}, esperado {sha256}); apaguei e não instalei nada. Pode ser rede interceptada ou uma versão trocada no servidor"
            ),
        ));
    }

    let tar = if cfg!(windows) { "tar.exe" } else { "tar" };
    let dest = staging.join("out");
    let disk = |e: std::io::Error| Fail::new(NO_DISK, e);
    platform::create_dir_private(&dest).map_err(disk)?;
    let mut ex = platform::program(tar);
    ex.arg("-xf").arg(archive).arg("-C").arg(&dest);
    let out = run(base, &mut ex, || {}).map_err(|e| {
        Fail::new(
            "falta o programa tar neste computador",
            format!("{tar}: {e}"),
        )
    })?;
    let _ = std::fs::remove_file(archive);
    if !out.status.success() {
        let plain = "não consegui abrir o arquivo baixado; confira se há espaço livre no disco";
        let detail = format!("extração falhou {}", said(&out));
        return Err(Fail::new(plain, detail));
    }

    let final_dir = base.join(sub);
    std::fs::create_dir_all(&final_dir).map_err(disk)?;
    let entries = std::fs::read_dir(&dest).map_err(disk)?;
    for entry in entries.flatten() {
        let target = final_dir.join(entry.file_name());
        let _ = std::fs::remove_dir_all(&target);
        let _ = std::fs::remove_file(&target);
        std::fs::rename(entry.path(), &target).map_err(disk)?;
    }
    let _ = std::fs::remove_dir_all(staging);
    Ok(())
}

/// Arquivo temporário privado (`0600`) em `data_dir/tmp/`, sempre removido ao sair do escopo.
struct TempAudio {
    path: PathBuf,
}

impl TempAudio {
    fn create(cfg: &Config, prefix: &str, bytes: &[u8]) -> Result<TempAudio, String> {
        let dir = cfg.data_dir.join("tmp");
        platform::create_dir_private(&dir).map_err(|e| e.to_string())?;
        let mut rnd = [0u8; 8];
        platform::random_bytes(&mut rnd).map_err(|e| e.to_string())?;
        let hex: String = rnd.iter().map(|b| format!("{b:02x}")).collect();
        let path = dir.join(format!("{prefix}-{}-{hex}.wav", std::process::id()));
        let mut f = platform::open_private(
            std::fs::OpenOptions::new().write(true).create_new(true),
            &path,
        )
        .map_err(|e| e.to_string())?;
        f.write_all(bytes).map_err(|e| e.to_string())?;
        f.flush().map_err(|e| e.to_string())?;
        Ok(TempAudio { path })
    }
}

impl Drop for TempAudio {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
    }
}

fn run_stt_cmd(cfg: &Config, argv: &[String], wav: &[u8], lang: &str) -> Result<String, String> {
    let tmp = TempAudio::create(cfg, "stt", wav)?;
    let wav_str = tmp.path.to_string_lossy();
    let (prog, rest) = argv
        .split_first()
        .ok_or_else(|| "comando_stt vazio".to_string())?;
    let mut cmd = platform::program(prog);
    platform::detach(&mut cmd);
    for a in rest {
        cmd.arg(a.replace("{wav}", &wav_str).replace("{lang}", lang));
    }
    let out = cmd
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("comando_stt ({prog}): {e}"))?;
    if !out.status.success() {
        return Err(format!(
            "comando_stt falhou ({}): {}",
            out.status,
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
}

fn run_tts_cmd(cfg: &Config, argv: &[String], text: &str) -> Result<Vec<u8>, String> {
    let tmp = TempAudio::create(cfg, "tts", &[])?;
    let wav_str = tmp.path.to_string_lossy();
    let (prog, rest) = argv
        .split_first()
        .ok_or_else(|| "comando_tts vazio".to_string())?;
    let mut cmd = platform::program(prog);
    platform::detach(&mut cmd);
    for a in rest {
        cmd.arg(a.replace("{wav}", &wav_str));
    }
    let mut child = cmd
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("comando_tts ({prog}): {e}"))?;
    if let Some(mut stdin) = child.stdin.take() {
        let _ = stdin.write_all(text.as_bytes());
    }
    let out = child
        .wait_with_output()
        .map_err(|e| format!("comando_tts ({prog}): {e}"))?;
    if !out.status.success() {
        return Err(format!(
            "comando_tts falhou ({}): {}",
            out.status,
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    let wav = std::fs::read(&tmp.path).map_err(|e| format!("comando_tts não gravou WAV: {e}"))?;
    if wav.len() < 44 {
        return Err("comando_tts gerou WAV vazio".into());
    }
    Ok(wav)
}

fn clean_lang(lang: &str) -> String {
    let trimmed = lang.trim();
    if (2..=12).contains(&trimmed.len())
        && trimmed
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-')
    {
        // Código curto (`pt`, `en`, `es`); `"auto"` deixa vazio para detecção.
        if trimmed.eq_ignore_ascii_case("auto") {
            String::new()
        } else {
            trimmed
                .split('-')
                .next()
                .unwrap_or("pt")
                .to_ascii_lowercase()
        }
    } else {
        "pt".into()
    }
}

/// Lê um WAV PCM 16-bit (mono ou estéreo, convertido para mono `f32` em `-1.0..=1.0`).
pub fn parse_wav(bytes: &[u8]) -> Result<(u32, Vec<f32>), String> {
    if bytes.len() < 44 || &bytes[0..4] != b"RIFF" || &bytes[8..12] != b"WAVE" {
        return Err("cabeçalho RIFF/WAVE ausente".into());
    }
    let mut pos = 12usize;
    let mut fmt: Option<(u16, u16, u32, u16)> = None;
    let mut data: Option<&[u8]> = None;
    while pos + 8 <= bytes.len() {
        let id = &bytes[pos..pos + 4];
        let size = u32::from_le_bytes(bytes[pos + 4..pos + 8].try_into().unwrap()) as usize;
        pos += 8;
        let end = pos.saturating_add(size).min(bytes.len());
        let chunk = &bytes[pos..end];
        if id == b"fmt " && chunk.len() >= 16 {
            let audio_format = u16::from_le_bytes([chunk[0], chunk[1]]);
            let channels = u16::from_le_bytes([chunk[2], chunk[3]]);
            let sample_rate = u32::from_le_bytes([chunk[4], chunk[5], chunk[6], chunk[7]]);
            let bits_per_sample = u16::from_le_bytes([chunk[14], chunk[15]]);
            fmt = Some((audio_format, channels, sample_rate, bits_per_sample));
        } else if id == b"data" {
            data = Some(chunk);
        }
        // Chunks WAV têm alinhamento em 2 bytes.
        pos = end + (size & 1);
    }
    let (audio_format, channels, sample_rate, bits) =
        fmt.ok_or_else(|| "bloco fmt ausente".to_string())?;
    if audio_format != 1 || bits != 16 {
        return Err(format!(
            "esperado PCM 16-bit (recebido formato {audio_format}, {bits} bits)"
        ));
    }
    if channels == 0 || channels > 2 {
        return Err(format!("canais não suportados: {channels}"));
    }
    if !(8_000..=96_000).contains(&sample_rate) {
        return Err(format!("taxa de amostragem inválida: {sample_rate} Hz"));
    }
    let data = data.ok_or_else(|| "bloco data ausente".to_string())?;
    let frame_bytes = (channels as usize) * 2;
    let frames = data.len() / frame_bytes;
    if frames == 0 {
        return Err("áudio sem amostras".into());
    }
    let mut out = Vec::with_capacity(frames);
    for f in 0..frames {
        let off = f * frame_bytes;
        let left = i16::from_le_bytes([data[off], data[off + 1]]) as f32 / 32768.0;
        let sample = if channels == 2 {
            let right = i16::from_le_bytes([data[off + 2], data[off + 3]]) as f32 / 32768.0;
            (left + right) * 0.5
        } else {
            left
        };
        out.push(sample);
    }
    Ok((sample_rate, out))
}

/// Escreve amostras mono `f32` (`-1.0..=1.0`) em WAV PCM 16-bit.
pub fn encode_wav(samples: &[f32], sample_rate: u32) -> Vec<u8> {
    let data_bytes = (samples.len() * 2) as u32;
    let riff_size = 36u32.saturating_add(data_bytes);
    let mut out = Vec::with_capacity(44 + samples.len() * 2);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&riff_size.to_le_bytes());
    out.extend_from_slice(b"WAVE");
    out.extend_from_slice(b"fmt ");
    out.extend_from_slice(&16u32.to_le_bytes()); // tamanho do fmt
    out.extend_from_slice(&1u16.to_le_bytes()); // PCM
    out.extend_from_slice(&1u16.to_le_bytes()); // mono
    out.extend_from_slice(&sample_rate.to_le_bytes());
    out.extend_from_slice(&(sample_rate * 2).to_le_bytes()); // byte rate
    out.extend_from_slice(&2u16.to_le_bytes()); // block align
    out.extend_from_slice(&16u16.to_le_bytes()); // bits/sample
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data_bytes.to_le_bytes());
    for &s in samples {
        let clamped = s.clamp(-1.0, 1.0);
        let q = (clamped * 32767.0).round() as i16;
        out.extend_from_slice(&q.to_le_bytes());
    }
    out
}

/// Reamostragem linear simples (ex.: 48 kHz ou 44,1 kHz -> 16 kHz).
pub fn resample_linear(samples: &[f32], from_rate: u32, to_rate: u32) -> Vec<f32> {
    if from_rate == to_rate || samples.is_empty() {
        return samples.to_vec();
    }
    let ratio = from_rate as f64 / to_rate as f64;
    let out_len = ((samples.len() as f64) / ratio).round().max(1.0) as usize;
    let mut out = Vec::with_capacity(out_len);
    for i in 0..out_len {
        let pos = i as f64 * ratio;
        let idx = pos as usize;
        let frac = (pos - idx as f64) as f32;
        let a = samples.get(idx).copied().unwrap_or(0.0);
        let b = samples.get(idx + 1).copied().unwrap_or(a);
        out.push(a + (b - a) * frac);
    }
    out
}

/// Pequeno WAV válido determinístico (0,15 s, 16 kHz mono) para o modo `--demo`.
pub fn synth_demo_wav() -> Vec<u8> {
    let sr = 16_000u32;
    let len = (sr as f32 * 0.15) as usize;
    let mut samples = Vec::with_capacity(len);
    for i in 0..len {
        let t = i as f32 / sr as f32;
        let env = (1.0 - (i as f32 / len as f32)).max(0.0);
        samples.push((2.0 * std::f32::consts::PI * 440.0 * t).sin() * 0.15 * env);
    }
    encode_wav(&samples, sr)
}

pub fn base64_encode(bytes: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = chunk.get(1).copied().unwrap_or(0) as u32;
        let b2 = chunk.get(2).copied().unwrap_or(0) as u32;
        let n = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((n >> 18) & 0x3f) as usize] as char);
        out.push(TABLE[((n >> 12) & 0x3f) as usize] as char);
        out.push(if chunk.len() > 1 {
            TABLE[((n >> 6) & 0x3f) as usize] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            TABLE[(n & 0x3f) as usize] as char
        } else {
            '='
        });
    }
    out
}

pub fn base64_decode(input: &str) -> Result<Vec<u8>, String> {
    let mut vals = Vec::with_capacity(input.len());
    for b in input.bytes() {
        if b.is_ascii_whitespace() {
            continue;
        }
        let v = match b {
            b'A'..=b'Z' => b - b'A',
            b'a'..=b'z' => b - b'a' + 26,
            b'0'..=b'9' => b - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            b'=' => 64,
            _ => return Err(format!("caractere base64 inválido: {}", b as char)),
        };
        vals.push(v);
    }
    if !vals.len().is_multiple_of(4) {
        return Err("comprimento base64 inválido".into());
    }
    let mut out = Vec::with_capacity((vals.len() / 4) * 3);
    for chunk in vals.as_chunks::<4>().0 {
        if chunk[0] == 64 || chunk[1] == 64 {
            return Err("padding base64 inválido".into());
        }
        let n0 = chunk[0] as u32;
        let n1 = chunk[1] as u32;
        let n2 = if chunk[2] == 64 { 0 } else { chunk[2] as u32 };
        let n3 = if chunk[3] == 64 { 0 } else { chunk[3] as u32 };
        let n = (n0 << 18) | (n1 << 12) | (n2 << 6) | n3;
        out.push(((n >> 16) & 0xff) as u8);
        if chunk[2] != 64 {
            out.push(((n >> 8) & 0xff) as u8);
        }
        if chunk[3] != 64 {
            out.push((n & 0xff) as u8);
        }
    }
    Ok(out)
}

/// Os arquivos que `status` procura, vazios: é o motor «instalado» do demo e dos testes.
pub(crate) fn fake_engines(base: &Path) -> std::io::Result<()> {
    let lib = if cfg!(windows) {
        "sherpa-onnx-c-api.dll"
    } else if cfg!(target_os = "linux") {
        "libsherpa-onnx-c-api.so"
    } else {
        "libsherpa-onnx-c-api.dylib"
    };
    let files = [
        format!("runtime/{lib}"),
        "parakeet/encoder.int8.onnx".into(),
        "parakeet/decoder.int8.onnx".into(),
        "parakeet/joiner.int8.onnx".into(),
        "parakeet/tokens.txt".into(),
        "parakeet/bpe.vocab".into(),
        "supertonic/duration_predictor.int8.onnx".into(),
        "supertonic/text_encoder.int8.onnx".into(),
        "supertonic/vector_estimator.int8.onnx".into(),
        "supertonic/vocoder.int8.onnx".into(),
        "supertonic/tts.json".into(),
        "supertonic/unicode_indexer.bin".into(),
        "supertonic/voice.bin".into(),
    ];
    for file in files {
        let path = base.join(file);
        std::fs::create_dir_all(path.parent().unwrap_or(base))?;
        std::fs::write(path, b"")?;
    }
    Ok(())
}

/// O download de mentira do `--demo`: sem rede, com o mesmo andamento e os mesmos estados. Com
/// `LEME_DEMO_VOZ=falha`, a primeira tentativa cai no meio.
mod demo {
    use super::{Fail, Part, Path, curl_reason, fake_engines};
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::time::Duration;

    static FAILED: AtomicBool = AtomicBool::new(false);

    pub fn fetch(part: &Part, mut tick: impl FnMut(u32)) -> Result<(), Fail> {
        // ~4 s os três arquivos: dá tempo de ver a barra, fechar e reabrir.
        let steps = (part.bytes / 20_000_000).max(2);
        for i in 1..=steps {
            std::thread::sleep(Duration::from_millis(110));
            let fail = std::env::var("LEME_DEMO_VOZ").is_ok_and(|v| v == "falha");
            if fail
                && i > steps / 2
                && part.sub != "runtime"
                && !FAILED.swap(true, Ordering::SeqCst)
            {
                return Err(Fail {
                    plain: curl_reason(Some(56)),
                    detail: "demo: conexão derrubada".into(),
                });
            }
            tick(part.bytes / steps * i);
        }
        Ok(())
    }

    pub fn install(base: &Path, part: &Part) -> Result<(), Fail> {
        std::thread::sleep(Duration::from_millis(1_000));
        if part.sub == "supertonic" {
            fake_engines(base).map_err(|e| Fail::new(super::NO_DISK, e))?;
        }
        Ok(())
    }
}

/// Carregador dinâmico sem crates para a API C oficial do `k2-fsa/sherpa-onnx` v2.0.4.
/// A biblioteca compartilhada só é mapeada na memória quando o operador usa transcrição ou síntese
/// neural local; parada, não consome RAM nem atrasa o boot do núcleo.
mod sherpa {
    use super::{
        find_c_api_lib, find_parakeet, find_supertonic, models_dir, names_file, runtime_lib_dir,
    };
    use crate::config::Config;
    use std::ffi::{CStr, CString, c_char, c_float, c_void};
    use std::path::{Path, PathBuf};
    use std::ptr;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, Mutex, OnceLock};

    // ---- Layouts C exatos da API C `sherpa-onnx` v2.0.4 (conferidos em sherpa-onnx-sys 2.0.4) ----

    #[repr(C)]
    #[derive(Copy, Clone)]
    struct FeatureConfig {
        sample_rate: i32,
        feature_dim: i32,
    }

    #[repr(C)]
    #[derive(Copy, Clone)]
    struct OfflineTransducerModelConfig {
        encoder: *const c_char,
        decoder: *const c_char,
        joiner: *const c_char,
    }

    #[repr(C)]
    #[derive(Copy, Clone)]
    struct OfflineSingleModelConfig {
        model: *const c_char,
    }

    #[repr(C)]
    #[derive(Copy, Clone)]
    struct OfflineWhisperModelConfig {
        encoder: *const c_char,
        decoder: *const c_char,
        language: *const c_char,
        task: *const c_char,
        tail_paddings: i32,
        enable_token_timestamps: i32,
        enable_segment_timestamps: i32,
    }

    #[repr(C)]
    #[derive(Copy, Clone)]
    struct OfflineSenseVoiceModelConfig {
        model: *const c_char,
        language: *const c_char,
        use_itn: i32,
    }

    #[repr(C)]
    #[derive(Copy, Clone)]
    struct OfflineMoonshineModelConfig {
        preprocessor: *const c_char,
        encoder: *const c_char,
        uncached_decoder: *const c_char,
        cached_decoder: *const c_char,
        merged_decoder: *const c_char,
    }

    #[repr(C)]
    #[derive(Copy, Clone)]
    struct OfflinePairModelConfig {
        encoder: *const c_char,
        decoder: *const c_char,
    }

    #[repr(C)]
    #[derive(Copy, Clone)]
    struct OfflineCanaryModelConfig {
        encoder: *const c_char,
        decoder: *const c_char,
        src_lang: *const c_char,
        tgt_lang: *const c_char,
        use_pnc: i32,
    }

    #[repr(C)]
    #[derive(Copy, Clone)]
    struct OfflineFunASRNanoModelConfig {
        encoder_adaptor: *const c_char,
        llm: *const c_char,
        embedding: *const c_char,
        tokenizer: *const c_char,
        system_prompt: *const c_char,
        user_prompt: *const c_char,
        max_new_tokens: i32,
        temperature: c_float,
        top_p: c_float,
        seed: i32,
        language: *const c_char,
        itn: i32,
        hotwords: *const c_char,
    }

    #[repr(C)]
    #[derive(Copy, Clone)]
    struct OfflineQwen3ASRModelConfig {
        conv_frontend: *const c_char,
        encoder: *const c_char,
        decoder: *const c_char,
        tokenizer: *const c_char,
        max_total_len: i32,
        max_new_tokens: i32,
        temperature: c_float,
        top_p: c_float,
        seed: i32,
        hotwords: *const c_char,
    }

    #[repr(C)]
    #[derive(Copy, Clone)]
    struct OfflineCohereTranscribeModelConfig {
        encoder: *const c_char,
        decoder: *const c_char,
        language: *const c_char,
        use_punct: i32,
        use_itn: i32,
    }

    #[repr(C)]
    #[derive(Copy, Clone)]
    struct OfflineModelConfig {
        transducer: OfflineTransducerModelConfig,
        paraformer: OfflineSingleModelConfig,
        nemo_ctc: OfflineSingleModelConfig,
        whisper: OfflineWhisperModelConfig,
        tdnn: OfflineSingleModelConfig,
        tokens: *const c_char,
        num_threads: i32,
        debug: i32,
        provider: *const c_char,
        model_type: *const c_char,
        modeling_unit: *const c_char,
        bpe_vocab: *const c_char,
        telespeech_ctc: *const c_char,
        sense_voice: OfflineSenseVoiceModelConfig,
        moonshine: OfflineMoonshineModelConfig,
        fire_red_asr: OfflinePairModelConfig,
        dolphin: OfflineSingleModelConfig,
        zipformer_ctc: OfflineSingleModelConfig,
        canary: OfflineCanaryModelConfig,
        wenet_ctc: OfflineSingleModelConfig,
        omnilingual: OfflineSingleModelConfig,
        medasr: OfflineSingleModelConfig,
        funasr_nano: OfflineFunASRNanoModelConfig,
        fire_red_asr_ctc: OfflineSingleModelConfig,
        qwen3_asr: OfflineQwen3ASRModelConfig,
        cohere_transcribe: OfflineCohereTranscribeModelConfig,
        w2v_bert_ctc: OfflineSingleModelConfig,
        kaldi: OfflineSingleModelConfig,
    }

    #[repr(C)]
    #[derive(Copy, Clone)]
    struct OfflineLMConfig {
        model: *const c_char,
        scale: c_float,
    }

    #[repr(C)]
    #[derive(Copy, Clone)]
    struct HomophoneReplacerConfig {
        dict_dir: *const c_char,
        lexicon: *const c_char,
        rule_fsts: *const c_char,
    }

    #[repr(C)]
    #[derive(Copy, Clone)]
    struct OfflineCtcFstDecoderConfig {
        graph: *const c_char,
        max_active: i32,
    }

    #[repr(C)]
    #[derive(Copy, Clone)]
    struct OfflineRecognizerConfig {
        feat_config: FeatureConfig,
        model_config: OfflineModelConfig,
        lm_config: OfflineLMConfig,
        decoding_method: *const c_char,
        max_active_paths: i32,
        hotwords_file: *const c_char,
        hotwords_score: c_float,
        rule_fsts: *const c_char,
        rule_fars: *const c_char,
        blank_penalty: c_float,
        hr: HomophoneReplacerConfig,
        ctc_fst_decoder_config: OfflineCtcFstDecoderConfig,
    }

    #[repr(C)]
    #[derive(Copy, Clone)]
    struct OfflineTtsVitsModelConfig {
        model: *const c_char,
        lexicon: *const c_char,
        tokens: *const c_char,
        data_dir: *const c_char,
        noise_scale: c_float,
        noise_scale_w: c_float,
        length_scale: c_float,
        dict_dir: *const c_char,
    }

    #[repr(C)]
    #[derive(Copy, Clone)]
    struct OfflineTtsMatchaModelConfig {
        acoustic_model: *const c_char,
        vocoder: *const c_char,
        lexicon: *const c_char,
        tokens: *const c_char,
        data_dir: *const c_char,
        noise_scale: c_float,
        length_scale: c_float,
        dict_dir: *const c_char,
    }

    #[repr(C)]
    #[derive(Copy, Clone)]
    struct OfflineTtsKokoroModelConfig {
        model: *const c_char,
        voices: *const c_char,
        tokens: *const c_char,
        data_dir: *const c_char,
        length_scale: c_float,
        dict_dir: *const c_char,
        lexicon: *const c_char,
        lang: *const c_char,
    }

    #[repr(C)]
    #[derive(Copy, Clone)]
    struct OfflineTtsKittenModelConfig {
        model: *const c_char,
        voices: *const c_char,
        tokens: *const c_char,
        data_dir: *const c_char,
        length_scale: c_float,
        lexicon: *const c_char,
    }

    #[repr(C)]
    #[derive(Copy, Clone)]
    struct OfflineTtsZipvoiceModelConfig {
        tokens: *const c_char,
        encoder: *const c_char,
        decoder: *const c_char,
        vocoder: *const c_char,
        data_dir: *const c_char,
        lexicon: *const c_char,
        feat_scale: c_float,
        t_shift: c_float,
        target_rms: c_float,
        guidance_scale: c_float,
    }

    #[repr(C)]
    #[derive(Copy, Clone)]
    struct OfflineTtsPocketModelConfig {
        lm_flow: *const c_char,
        lm_main: *const c_char,
        encoder: *const c_char,
        decoder: *const c_char,
        text_conditioner: *const c_char,
        vocab_json: *const c_char,
        token_scores_json: *const c_char,
        voice_embedding_cache_capacity: i32,
    }

    #[repr(C)]
    #[derive(Copy, Clone)]
    struct OfflineTtsSupertonicModelConfig {
        duration_predictor: *const c_char,
        text_encoder: *const c_char,
        vector_estimator: *const c_char,
        vocoder: *const c_char,
        tts_json: *const c_char,
        unicode_indexer: *const c_char,
        voice_style: *const c_char,
    }

    #[repr(C)]
    #[derive(Copy, Clone)]
    struct OfflineTtsModelConfig {
        vits: OfflineTtsVitsModelConfig,
        num_threads: i32,
        debug: i32,
        provider: *const c_char,
        matcha: OfflineTtsMatchaModelConfig,
        kokoro: OfflineTtsKokoroModelConfig,
        kitten: OfflineTtsKittenModelConfig,
        zipvoice: OfflineTtsZipvoiceModelConfig,
        pocket: OfflineTtsPocketModelConfig,
        supertonic: OfflineTtsSupertonicModelConfig,
    }

    #[repr(C)]
    #[derive(Copy, Clone)]
    struct OfflineTtsConfig {
        model: OfflineTtsModelConfig,
        rule_fsts: *const c_char,
        max_num_sentences: i32,
        rule_fars: *const c_char,
        silence_scale: c_float,
    }

    #[repr(C)]
    #[derive(Copy, Clone)]
    struct GeneratedAudio {
        samples: *const f32,
        n: i32,
        sample_rate: i32,
    }

    #[repr(C)]
    #[derive(Copy, Clone)]
    struct GenerationConfig {
        silence_scale: c_float,
        speed: c_float,
        sid: i32,
        reference_audio: *const f32,
        reference_audio_len: i32,
        reference_sample_rate: i32,
        reference_text: *const c_char,
        num_steps: i32,
        extra: *const c_char,
        phoneme_codepoints: *const i32,
        phoneme_codepoints_lens: *const i32,
        phoneme_codepoints_num_sentences: i32,
        tokens: *const *const c_char,
        tokens_lens: *const i32,
        tokens_num_sentences: i32,
    }

    type FnCreateRec = unsafe extern "C" fn(*const OfflineRecognizerConfig) -> *const c_void;
    type FnDestroyRec = unsafe extern "C" fn(*const c_void);
    type FnCreateStream = unsafe extern "C" fn(*const c_void) -> *const c_void;
    type FnDestroyStream = unsafe extern "C" fn(*const c_void);
    type FnAcceptWave = unsafe extern "C" fn(*const c_void, i32, *const f32, i32);
    type FnDecode = unsafe extern "C" fn(*const c_void, *const c_void);
    type FnResultJson = unsafe extern "C" fn(*const c_void) -> *const c_char;
    type FnDestroyJson = unsafe extern "C" fn(*const c_char);

    type FnCreateTts = unsafe extern "C" fn(*const OfflineTtsConfig) -> *const c_void;
    type FnDestroyTts = unsafe extern "C" fn(*const c_void);
    type FnGenTts = unsafe extern "C" fn(
        *const c_void,
        *const c_char,
        *const GenerationConfig,
        *const c_void,
        *mut c_void,
    ) -> *const GeneratedAudio;
    type FnDestroyAudio = unsafe extern "C" fn(*const GeneratedAudio);

    struct Api {
        _lib: DynLib,
        create_rec: FnCreateRec,
        destroy_rec: FnDestroyRec,
        create_stream: FnCreateStream,
        destroy_stream: FnDestroyStream,
        accept_wave: FnAcceptWave,
        decode: FnDecode,
        result_json: FnResultJson,
        destroy_json: FnDestroyJson,
        create_tts: FnCreateTts,
        destroy_tts: FnDestroyTts,
        gen_tts: FnGenTts,
        destroy_audio: FnDestroyAudio,
    }

    // SAFETY: os ponteiros de função e handles carregados são imutáveis depois da carga.
    unsafe impl Send for Api {}
    unsafe impl Sync for Api {}

    struct DynLib {
        _deps: Vec<*mut c_void>,
        handle: *mut c_void,
    }

    // SAFETY: handles de biblioteca do sistema são seguros para compartilhar enquanto vivos.
    unsafe impl Send for DynLib {}
    unsafe impl Sync for DynLib {}

    impl Drop for DynLib {
        fn drop(&mut self) {
            unsafe {
                close_lib(self.handle);
                for dep in self._deps.drain(..).rev() {
                    close_lib(dep);
                }
            }
        }
    }

    #[cfg(windows)]
    fn open_lib_dir(dir: &Path, c_api: &Path) -> Result<DynLib, String> {
        use std::os::windows::ffi::OsStrExt;
        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn LoadLibraryExW(path: *const u16, file: *mut c_void, flags: u32) -> *mut c_void;
            fn GetLastError() -> u32;
        }
        // `LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_DEFAULT_DIRS`: acha
        // `onnxruntime.dll` na mesma pasta sem mexer no `PATH`.
        const FLAGS: u32 = 0x0000_1100;
        let _ = dir;
        let wide: Vec<u16> = c_api
            .as_os_str()
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        // SAFETY: `wide` é uma string UTF-16 terminada em nulo válida.
        let handle = unsafe { LoadLibraryExW(wide.as_ptr(), ptr::null_mut(), FLAGS) };
        if handle.is_null() {
            // SAFETY: lê o último erro da thread atual do Win32.
            let err = unsafe { GetLastError() };
            return Err(format!(
                "não carreguei {} (erro Win32 {err})",
                c_api.display()
            ));
        }
        Ok(DynLib {
            _deps: Vec::new(),
            handle,
        })
    }

    #[cfg(windows)]
    unsafe fn get_sym(lib: &DynLib, name: &CStr) -> Option<*const c_void> {
        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn GetProcAddress(module: *mut c_void, name: *const c_char) -> *const c_void;
        }
        // SAFETY: `lib.handle` é um HMODULE válido e `name` é terminado em nulo.
        let p = unsafe { GetProcAddress(lib.handle, name.as_ptr()) };
        (!p.is_null()).then_some(p)
    }

    #[cfg(windows)]
    unsafe fn close_lib(handle: *mut c_void) {
        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn FreeLibrary(module: *mut c_void) -> i32;
        }
        if !handle.is_null() {
            // SAFETY: fecha um HMODULE previamente retornado por LoadLibraryExW.
            unsafe {
                FreeLibrary(handle);
            }
        }
    }

    #[cfg(unix)]
    fn open_lib_dir(dir: &Path, c_api: &Path) -> Result<DynLib, String> {
        unsafe extern "C" {
            fn dlopen(filename: *const c_char, flag: i32) -> *mut c_void;
            fn dlerror() -> *const c_char;
        }
        const RTLD_LAZY: i32 = 0x0001;
        const RTLD_GLOBAL: i32 = 0x0100;
        let mut deps = Vec::new();
        // Pré-carrega `libonnxruntime.so` se estiver na mesma pasta, para o `libsherpa-onnx-c-api.so`
        // resolver símbolos mesmo sem RPATH `$ORIGIN`.
        for dep_name in ["libonnxruntime.so", "libonnxruntime.dylib"] {
            let dep = dir.join(dep_name);
            if dep.is_file()
                && let Ok(c) = CString::new(dep.to_string_lossy().as_bytes())
            {
                // SAFETY: `c` é CString válido.
                let h = unsafe { dlopen(c.as_ptr(), RTLD_LAZY | RTLD_GLOBAL) };
                if !h.is_null() {
                    deps.push(h);
                }
            }
        }
        let c = CString::new(c_api.to_string_lossy().as_bytes())
            .map_err(|_| "caminho da biblioteca com byte nulo".to_string())?;
        // SAFETY: `c` é CString válido.
        let handle = unsafe { dlopen(c.as_ptr(), RTLD_LAZY) };
        if handle.is_null() {
            // SAFETY: `dlerror` devolve string C válida ou nula.
            let msg = unsafe {
                let p = dlerror();
                if p.is_null() {
                    "erro desconhecido".into()
                } else {
                    CStr::from_ptr(p).to_string_lossy().into_owned()
                }
            };
            for dep in deps.into_iter().rev() {
                unsafe { close_lib(dep) };
            }
            return Err(format!("não carreguei {}: {msg}", c_api.display()));
        }
        Ok(DynLib {
            _deps: deps,
            handle,
        })
    }

    #[cfg(unix)]
    unsafe fn get_sym(lib: &DynLib, name: &CStr) -> Option<*const c_void> {
        unsafe extern "C" {
            fn dlsym(handle: *mut c_void, symbol: *const c_char) -> *mut c_void;
        }
        // SAFETY: `lib.handle` é handle válido do `dlopen` e `name` é terminado em nulo.
        let p = unsafe { dlsym(lib.handle, name.as_ptr()) };
        (!p.is_null()).then_some(p.cast_const())
    }

    #[cfg(unix)]
    unsafe fn close_lib(handle: *mut c_void) {
        unsafe extern "C" {
            fn dlclose(handle: *mut c_void) -> i32;
        }
        if !handle.is_null() {
            // SAFETY: fecha handle aberto por `dlopen`.
            unsafe {
                dlclose(handle);
            }
        }
    }

    impl Api {
        fn load(dir: &Path) -> Result<Api, String> {
            let c_api = find_c_api_lib(dir).ok_or_else(|| {
                "motor sherpa-onnx não encontrado: abra Configurações › Voz para baixar".to_string()
            })?;
            let lib = open_lib_dir(dir, &c_api)?;
            macro_rules! sym {
                ($name:literal, $ty:ty) => {{
                    let cname = CStr::from_bytes_with_nul(concat!($name, "\0").as_bytes()).unwrap();
                    let raw = unsafe { get_sym(&lib, cname) }
                        .ok_or_else(|| format!("símbolo {} ausente no sherpa-onnx", $name))?;
                    // SAFETY: assinatura conferida com `sherpa-onnx-c-api` v2.0.4.
                    unsafe { std::mem::transmute::<*const c_void, $ty>(raw) }
                }};
            }
            let create_rec = sym!("SherpaOnnxCreateOfflineRecognizer", FnCreateRec);
            let destroy_rec = sym!("SherpaOnnxDestroyOfflineRecognizer", FnDestroyRec);
            let create_stream = sym!("SherpaOnnxCreateOfflineStream", FnCreateStream);
            let destroy_stream = sym!("SherpaOnnxDestroyOfflineStream", FnDestroyStream);
            let accept_wave = sym!("SherpaOnnxAcceptWaveformOffline", FnAcceptWave);
            let decode = sym!("SherpaOnnxDecodeOfflineStream", FnDecode);
            let result_json = sym!("SherpaOnnxGetOfflineStreamResultAsJson", FnResultJson);
            let destroy_json = sym!("SherpaOnnxDestroyOfflineStreamResultJson", FnDestroyJson);
            let create_tts = sym!("SherpaOnnxCreateOfflineTts", FnCreateTts);
            let destroy_tts = sym!("SherpaOnnxDestroyOfflineTts", FnDestroyTts);
            let gen_tts = sym!("SherpaOnnxOfflineTtsGenerateWithConfig", FnGenTts);
            let destroy_audio = sym!("SherpaOnnxDestroyOfflineTtsGeneratedAudio", FnDestroyAudio);
            Ok(Api {
                _lib: lib,
                create_rec,
                destroy_rec,
                create_stream,
                destroy_stream,
                accept_wave,
                decode,
                result_json,
                destroy_json,
                create_tts,
                destroy_tts,
                gen_tts,
                destroy_audio,
            })
        }
    }

    fn cached_api(base: &Path) -> Result<Arc<Api>, String> {
        type CachedApi = Option<(PathBuf, Arc<Api>)>;
        static CACHE: OnceLock<Mutex<CachedApi>> = OnceLock::new();
        let dir = runtime_lib_dir(base).ok_or_else(|| {
            "motor sherpa-onnx não instalado: abra Configurações › Voz para baixar".to_string()
        })?;
        let mut guard = CACHE.get_or_init(|| Mutex::new(None)).lock().unwrap();
        if let Some((cached_dir, api)) = guard.as_ref()
            && cached_dir == &dir
        {
            return Ok(Arc::clone(api));
        }
        let api = Arc::new(Api::load(&dir)?);
        *guard = Some((dir, Arc::clone(&api)));
        Ok(api)
    }

    fn cstr(s: &str, bag: &mut Vec<CString>) -> *const c_char {
        let c = CString::new(s).unwrap_or_default();
        let p = c.as_ptr();
        bag.push(c);
        p
    }

    /// O modelo de transcrição na memória (~1 GB).
    struct Recognizer {
        api: Arc<Api>,
        ptr: *const c_void,
    }

    // SAFETY: o ponteiro é do objeto que `create_rec` devolveu; um dono só por vez o usa e o solta.
    unsafe impl Send for Recognizer {}

    impl Drop for Recognizer {
        fn drop(&mut self) {
            // SAFETY: `ptr` é não-nulo e solto uma vez só.
            unsafe { (self.api.destroy_rec)(self.ptr) };
            // A glibc guarda para si o que o modelo soltou (~800 MB); aqui ela devolve ao sistema.
            #[cfg(all(target_os = "linux", target_env = "gnu"))]
            {
                unsafe extern "C" {
                    fn malloc_trim(pad: usize) -> i32;
                }
                // SAFETY: não toca em memória em uso, e pode ser chamada de qualquer thread.
                unsafe { malloc_trim(0) };
            }
        }
    }

    /// O modelo que a gravação em andamento já carregou, e se ela ainda o quer.
    static WARM: Mutex<Option<Recognizer>> = Mutex::new(None);
    static WANTED: AtomicBool = AtomicBool::new(false);

    /// A gravação começou (`on`) ou foi cancelada: o modelo carrega enquanto a pessoa fala, e não depois. Quem chama
    /// não espera, e a ordem das chamadas é a que vale.
    pub fn warm(cfg: &Config, names: Vec<String>, on: bool) {
        WANTED.store(on, Ordering::SeqCst);
        let cfg = cfg.clone();
        std::thread::spawn(move || {
            let mut warm = WARM.lock().unwrap_or_else(|e| e.into_inner());
            if WANTED.load(Ordering::SeqCst) && warm.is_none() {
                // A falha não se diz aqui: `transcribe` tenta de novo e a conta.
                let names = names_file(&cfg, &names);
                *warm = load(&models_dir(&cfg), names.as_ref().map(|f| &*f.path)).ok();
            }
            if !WANTED.load(Ordering::SeqCst) {
                *warm = None;
            }
        });
    }

    /// `names`: o arquivo dos nomes a esperar, um por linha; só é lido aqui.
    fn load(base: &Path, names: Option<&Path>) -> Result<Recognizer, String> {
        let api = cached_api(base)?;
        let dir = find_parakeet(base).ok_or_else(|| {
            "modelo de transcrição não instalado: abra Configurações › Voz para baixar".to_string()
        })?;
        let mut bag = Vec::new();
        let mut file = |name: &str| cstr(&dir.join(name).to_string_lossy(), &mut bag);
        // SAFETY: a struct C começa em zeros (ponteiros nulos e inteiros 0) antes de se preencher o que este
        // modelo usa.
        let mut c: OfflineRecognizerConfig = unsafe { std::mem::zeroed() };
        c.feat_config = FeatureConfig {
            sample_rate: 16_000,
            feature_dim: 80,
        };
        c.model_config.transducer.encoder = file("encoder.int8.onnx");
        c.model_config.transducer.decoder = file("decoder.int8.onnx");
        c.model_config.transducer.joiner = file("joiner.int8.onnx");
        c.model_config.tokens = file("tokens.txt");
        c.model_config.bpe_vocab = file("bpe.vocab");
        c.model_config.model_type = cstr("nemo_transducer", &mut bag);
        c.model_config.modeling_unit = cstr("bpe", &mut bag);
        // Metade dos núcleos: o computador continua da pessoa.
        let cores = std::thread::available_parallelism().map_or(4, |n| n.get());
        c.model_config.num_threads = (cores / 2).clamp(2, 4) as i32;
        c.model_config.provider = cstr("cpu", &mut bag);
        c.decoding_method = cstr("modified_beam_search", &mut bag);
        c.max_active_paths = 4;
        if let Some(names) = names {
            c.hotwords_file = cstr(&names.to_string_lossy(), &mut bag);
            c.hotwords_score = 1.5;
        }
        // SAFETY: `c` e as CStrings de `bag` vivem até o fim da chamada.
        let ptr = unsafe { (api.create_rec)(&c) };
        if ptr.is_null() {
            return Err("não consegui abrir o modelo de transcrição".into());
        }
        Ok(Recognizer {
            api,
            ptr: ptr.cast(),
        })
    }

    pub fn transcribe(base: &Path, pcm16k: &[f32], names: Option<&Path>) -> Result<String, String> {
        // Espera o que ainda carrega; só depois de pegá-lo ele deixa de ser querido, senão a carga o jogaria fora.
        // Usado, ele sai da memória no fim desta função.
        let warm = {
            let mut warm = WARM.lock().unwrap_or_else(|e| e.into_inner());
            WANTED.store(false, Ordering::SeqCst);
            warm.take()
        };
        let rec = warm.map_or_else(|| load(base, names), Ok)?;
        let (api, rec) = (&rec.api, rec.ptr.cast());
        super::transcribe_in_chunks(pcm16k, |pcm16k| {
            // SAFETY: `rec` é não-nulo e válido.
            let stream = unsafe { (api.create_stream)(rec) };
            if stream.is_null() {
                return Err("não consegui criar stream de transcrição".into());
            }
            // SAFETY: `pcm16k` é slice válido de f32 com comprimento `pcm16k.len()`.
            unsafe {
                (api.accept_wave)(stream, 16_000, pcm16k.as_ptr(), pcm16k.len() as i32);
                (api.decode)(rec, stream);
            }
            // SAFETY: `stream` é válido; o JSON retornado é liberado com `destroy_json`.
            let raw = unsafe { (api.result_json)(stream) };
            let text = if raw.is_null() {
                String::new()
            } else {
                let json_str = unsafe { CStr::from_ptr(raw) }
                    .to_string_lossy()
                    .into_owned();
                unsafe { (api.destroy_json)(raw) };
                serde_json::from_str::<serde_json::Value>(&json_str)
                    .ok()
                    .and_then(|v| v["text"].as_str().map(String::from))
                    .unwrap_or_default()
            };
            unsafe { (api.destroy_stream)(stream) };
            Ok(text)
        })
    }

    /// Um trecho de texto para amostras e taxa.
    pub type Synth<'a> = dyn FnMut(&str) -> Result<(Vec<f32>, u32), String> + 'a;

    /// Carrega o modelo uma vez e entrega a `with` a função que sintetiza um trecho.
    pub fn speak(
        base: &Path,
        sid: i32,
        speed: f32,
        with: impl FnOnce(&mut Synth) -> Result<(), String>,
    ) -> Result<(), String> {
        let api = cached_api(base)?;
        let dir = find_supertonic(base).ok_or_else(|| {
            "voz neural Supertonic-3 não instalada: abra Configurações › Voz para baixar"
                .to_string()
        })?;
        let mut bag = Vec::new();
        // SAFETY: structs C zeradas antes de preencher os campos do Supertonic-3.
        let mut cfg: OfflineTtsConfig = unsafe { std::mem::zeroed() };
        cfg.model.num_threads = 2;
        cfg.model.provider = cstr("cpu", &mut bag);
        cfg.model.supertonic = OfflineTtsSupertonicModelConfig {
            duration_predictor: cstr(
                &dir.join("duration_predictor.int8.onnx").to_string_lossy(),
                &mut bag,
            ),
            text_encoder: cstr(
                &dir.join("text_encoder.int8.onnx").to_string_lossy(),
                &mut bag,
            ),
            vector_estimator: cstr(
                &dir.join("vector_estimator.int8.onnx").to_string_lossy(),
                &mut bag,
            ),
            vocoder: cstr(&dir.join("vocoder.int8.onnx").to_string_lossy(), &mut bag),
            tts_json: cstr(&dir.join("tts.json").to_string_lossy(), &mut bag),
            unicode_indexer: cstr(&dir.join("unicode_indexer.bin").to_string_lossy(), &mut bag),
            voice_style: cstr(&dir.join("voice.bin").to_string_lossy(), &mut bag),
        };
        cfg.silence_scale = 0.2;

        // SAFETY: `cfg` e `bag` vivem durante `create_tts`.
        let tts = unsafe { (api.create_tts)(&cfg) };
        if tts.is_null() {
            return Err("não consegui inicializar o modelo Supertonic-3".into());
        }
        let result = with(&mut |text: &str| {
            let mut gen_bag = Vec::new();
            let c_text = cstr(text, &mut gen_bag);
            let c_extra = cstr(r#"{"lang":"pt"}"#, &mut gen_bag);
            // SAFETY: struct C zerada antes de preencher os campos de geração.
            let mut gen_cfg: GenerationConfig = unsafe { std::mem::zeroed() };
            gen_cfg.silence_scale = 0.2;
            gen_cfg.speed = speed;
            gen_cfg.sid = sid;
            gen_cfg.num_steps = 5;
            gen_cfg.extra = c_extra;

            // SAFETY: `tts`, `c_text`, `gen_cfg` e `gen_bag` são válidos durante a chamada.
            let audio =
                unsafe { (api.gen_tts)(tts, c_text, &gen_cfg, ptr::null(), ptr::null_mut()) };
            if audio.is_null() {
                return Err("Supertonic-3 não gerou áudio".into());
            }
            // SAFETY: `audio` é ponteiro não-nulo retornado por `sherpa-onnx`, válido até `destroy_audio`.
            let (samples, sr) = unsafe {
                let a = &*audio;
                let slice = if a.samples.is_null() || a.n <= 0 {
                    &[]
                } else {
                    std::slice::from_raw_parts(a.samples, a.n as usize)
                };
                (slice.to_vec(), a.sample_rate.max(8_000) as u32)
            };
            unsafe { (api.destroy_audio)(audio) };
            if samples.is_empty() {
                return Err("Supertonic-3 gerou áudio vazio".into());
            }
            Ok((samples, sr))
        });
        unsafe { (api.destroy_tts)(tts) };
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wav_and_base64_round_trip_mono_and_stereo() {
        let orig = vec![0.0f32, 0.5, -0.5, 0.25, -0.25, 0.99, -0.99];
        let wav = encode_wav(&orig, 16_000);
        let b64 = base64_encode(&wav);
        let decoded = base64_decode(&b64).unwrap();
        assert_eq!(decoded, wav);
        let (sr, samples) = parse_wav(&decoded).unwrap();
        assert_eq!(sr, 16_000);
        assert_eq!(samples.len(), orig.len());
        for (a, b) in orig.iter().zip(samples.iter()) {
            assert!((a - b).abs() < 0.001, "{a} vs {b}");
        }
        // Reamostragem 48 kHz -> 16 kHz reduz para ~1/3.
        let r = resample_linear(&vec![0.1; 480], 48_000, 16_000);
        assert_eq!(r.len(), 160);
    }

    #[test]
    fn rejects_invalid_wav_and_oversized_input() {
        assert!(parse_wav(b"not a wav").is_err());
        assert!(base64_decode("!!!").is_err());
        let cfg = test_config("oversize");
        let huge = "A".repeat((MAX_WAV_BYTES / 3 + 10) * 4);
        let (text, err) = transcribe(&cfg, &huge, Some("pt"), &[]);
        assert!(text.is_empty());
        assert!(err.unwrap().contains("15 MB"));
        let _ = std::fs::remove_dir_all(&cfg.data_dir);
    }

    #[test]
    fn temp_audio_is_private_and_cleaned_up_immediately() {
        let cfg = test_config("temp");
        let path = {
            let tmp = TempAudio::create(&cfg, "stt", &synth_demo_wav()).unwrap();
            assert!(tmp.path.is_file());
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let mode = std::fs::metadata(&tmp.path).unwrap().permissions().mode();
                assert_eq!(mode & 0o777, 0o600);
            }
            tmp.path.clone()
        };
        assert!(
            !path.exists(),
            "arquivo temporário de voz deve sumir ao sair"
        );
        let _ = std::fs::remove_dir_all(&cfg.data_dir);
    }

    #[test]
    fn local_command_stt_redacts_secrets_and_cleans_temp() {
        let cfg = test_config("cmd");
        let script_dir = cfg.data_dir.join("bin");
        std::fs::create_dir_all(&script_dir).unwrap();
        std::fs::create_dir_all(&cfg.conf_dir).unwrap();
        #[cfg(windows)]
        let script = {
            let p = script_dir.join("fake-stt.cmd");
            std::fs::write(
                &p,
                "@echo off\r\necho token ghp_123456789012345678901234567890123456 ok\r\n",
            )
            .unwrap();
            p
        };
        #[cfg(not(windows))]
        let script = {
            let p = script_dir.join("fake-stt.sh");
            std::fs::write(
                &p,
                "#!/bin/sh\necho 'token ghp_123456789012345678901234567890123456 ok'\n",
            )
            .unwrap();
            p
        };
        let toml_cmd = run_script(&script);
        std::fs::write(
            cfg.conf_dir.join("config.toml"),
            format!("[voz]\ncomando_stt = [{toml_cmd}, \"{{wav}}\"]\n"),
        )
        .unwrap();
        let st = status(&cfg);
        assert!(st.stt_ready && st.stt_engine == "comando local");
        let wav_b64 = base64_encode(&synth_demo_wav());
        let (text, err) = transcribe(&cfg, &wav_b64, Some("pt"), &[]);
        assert!(err.is_none(), "{err:?}");
        assert!(!text.contains("ghp_"), "segredo não redigido: {text}");
        assert!(text.contains("ok"), "{text}");
        // Nenhum arquivo temporário sobrou.
        let leftovers = std::fs::read_dir(cfg.data_dir.join("tmp"))
            .map(|rd| rd.count())
            .unwrap_or(0);
        assert_eq!(leftovers, 0);
        let _ = std::fs::remove_dir_all(&cfg.data_dir);
        let _ = std::fs::remove_dir_all(&cfg.conf_dir);
    }

    #[cfg(unix)]
    #[test]
    fn the_operator_command_output_is_only_emptied_when_it_is_all_sound_notes() {
        let cfg = test_config("notas");
        std::fs::create_dir_all(&cfg.conf_dir).unwrap();
        let said = cfg.conf_dir.join("stt.txt");
        let path = serde_json::to_string(&said.to_string_lossy().into_owned()).unwrap();
        std::fs::write(
            cfg.conf_dir.join("config.toml"),
            format!("[voz]\ncomando_stt = [\"cat\", {path}]\n"),
        )
        .unwrap();
        let wav_b64 = base64_encode(&synth_demo_wav());
        let heard = |output: &str| {
            std::fs::write(&said, output).unwrap();
            let (text, err) = transcribe(&cfg, &wav_b64, Some("pt"), &[]);
            assert!(err.is_none(), "{err:?}");
            text
        };
        for kept in [
            "corrija items[0] e items[1]",
            "marque [x] na lista",
            "veja [o anexo] e responda",
            "linha um\nlinha dois",
            "(ver anexo)",
            "[o anexo]",
            "[Música] oi",
        ] {
            assert_eq!(heard(&format!(" {kept} \n")), kept);
        }
        for dropped in [
            "[Música]",
            "[SOM DE FUNDO] [Música]",
            "(música) *risos*.",
            "[BLANK_AUDIO]",
            "♪ ♪",
        ] {
            assert_eq!(heard(dropped), "", "{dropped}");
        }
        let _ = std::fs::remove_dir_all(&cfg.data_dir);
        let _ = std::fs::remove_dir_all(&cfg.conf_dir);
    }

    #[test]
    fn sha256_matches_known_vectors() {
        let dir = std::env::temp_dir().join(format!("leme-sha-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let hash = |bytes: &[u8]| {
            let f = dir.join("f");
            std::fs::write(&f, bytes).unwrap();
            sha256_file(&f).unwrap()
        };
        assert_eq!(
            hash(b""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        assert_eq!(
            hash(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        // 56 bytes: o preenchimento cai num segundo bloco.
        assert_eq!(
            hash(b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq"),
            "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1"
        );
        // Mais de um bloco de leitura (1 MiB) e de 64 bytes.
        assert_eq!(
            hash(&vec![b'a'; 1_000_000]),
            "cdc76e5c9914fb9281a1c7e284d73e67f1809a48a497200e046d39ccc7112cd0"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn download_with_wrong_hash_is_refused_and_nothing_is_installed() {
        let base = std::env::temp_dir().join(format!("leme-hash-{}", std::process::id()));
        let staging = base.join(".runtime.tmp");
        std::fs::create_dir_all(&staging).unwrap();
        let archive = staging.join("archive.tar.bz2");
        std::fs::write(&archive, b"nao e um runtime de verdade").unwrap();
        let err = install_archive(&base, "runtime", &staging, &archive, &"0".repeat(64))
            .expect_err("hash errado deve ser recusado")
            .detail;
        assert!(err.contains("não é o esperado"), "{err}");
        assert!(!archive.exists(), "o baixado é apagado");
        assert!(!base.join("runtime").exists(), "nada é instalado");
        assert!(runtime_lib_dir(&base).is_none(), "nada para carregar");
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn the_names_go_to_the_engine_as_people_say_them() {
        let known = [
            "loja/portal-de_fretes",
            "acme/日本",
            "um quadro de nome comprido",
            "ab",
            "merge",
        ];
        let names = spoken_names(known.map(String::from));
        assert_eq!(names[..JARGON.len()], JARGON);
        assert_eq!(names[JARGON.len()..], ["portal de fretes"]);
    }

    #[test]
    fn every_pinned_hash_is_a_sha256() {
        let ok = |h: &str| h.len() == 64 && h.bytes().all(|b| b.is_ascii_hexdigit());
        assert!(ok(PARAKEET_SHA256) && ok(SUPERTONIC_SHA256));
        if let Some((_, sha, _)) = runtime_archive() {
            assert!(ok(sha));
        }
    }

    #[test]
    fn long_text_is_split_without_losing_a_word() {
        let text = "Primeira frase. ".repeat(600) + "\n\n" + &"palavra ".repeat(900);
        let chunks = split_chunks(&text, MAX_TTS_CHARS);
        assert!(chunks.len() >= 3);
        assert!(chunks.iter().all(|c| c.chars().count() <= MAX_TTS_CHARS));
        let words = |s: &str| s.split_whitespace().count();
        assert_eq!(chunks.iter().map(|c| words(c)).sum::<usize>(), words(&text));
        // sem espaço nenhum, corta no limite e mesmo assim nada se perde
        let solid = "x".repeat(9_000);
        let parts = split_chunks(&solid, MAX_TTS_CHARS);
        assert_eq!(parts.iter().map(|c| c.len()).sum::<usize>(), 9_000);
        assert_eq!(split_chunks("curto", MAX_TTS_CHARS), vec!["curto"]);
    }

    #[test]
    fn speak_refuses_text_over_the_total_limit_instead_of_clipping() {
        let cfg = test_config("longo");
        let (wavs, result) = spoken(&cfg, &"a ".repeat(MAX_TTS_TOTAL_CHARS));
        assert!(wavs.is_empty());
        assert!(result.unwrap_err().contains("longo demais"));
    }

    #[test]
    fn a_second_download_is_refused_while_another_holds_the_lock() {
        let cfg = test_config("trava");
        let base = models_dir(&cfg);
        fake_engines(&base).unwrap();
        // Outro processo (o app ou o `leme voz baixar`) com a trava na mão.
        let lock = std::fs::File::create(base.join(".lock")).unwrap();
        lock.try_lock().unwrap();
        let st = download_models(&cfg, |_| {});
        let msg = st.message.unwrap_or_default();
        assert!(msg.contains("já há um download"), "{msg}");
        assert!(!st.downloading, "o botão da tela volta a valer");
        unlock(lock);
        let st = download_models(&cfg, |_| {});
        assert_eq!(st.message.as_deref(), Some("motores de voz prontos"));
        let _ = std::fs::remove_dir_all(&cfg.data_dir);
    }

    /// O começo da lista de `comando_stt`/`comando_tts` que roda o script do teste. No Unix ele vai
    /// pelo `sh`: executar um arquivo recém-escrito dá «Text file busy» quando outro teste está
    /// abrindo um programa nesse instante.
    fn run_script(script: &Path) -> String {
        let path = serde_json::to_string(&script.to_string_lossy().into_owned()).unwrap();
        if cfg!(windows) {
            path
        } else {
            format!("\"sh\", {path}")
        }
    }

    /// Solta a trava de verdade: só fechar o arquivo não basta enquanto o filho que outro teste
    /// está abrindo (entre o `fork` e o `exec`) tiver uma cópia do descritor.
    fn unlock(lock: std::fs::File) {
        lock.unlock().unwrap();
    }

    /// Um motor de mentira com um limite: só lê os primeiros 30 s do que recebe, e ouve
    /// uma «palavra» (o número dela) em cada trecho de som.
    fn short_sighted(pcm: &[f32]) -> Result<String, String> {
        let heard = &pcm[..pcm.len().min(30 * 16_000)];
        Ok(heard
            .split(|s| *s == 0.0)
            .filter(|w| !w.is_empty())
            .map(|w| format!("{}", (w[0] * 100.0).round()))
            .collect::<Vec<_>>()
            .join(" "))
    }

    #[test]
    fn a_dictation_longer_than_thirty_seconds_comes_out_whole() {
        // 70 s: uma palavra de 0,8 s e uma pausa de 0,2 s por segundo.
        let pcm: Vec<f32> = (1..=70)
            .flat_map(|n| {
                let mut second = vec![n as f32 / 100.0; 12_800];
                second.resize(16_000, 0.0);
                second
            })
            .collect();
        let text = transcribe_in_chunks(&pcm, short_sighted).unwrap();
        let said: Vec<String> = (1..=70).map(|n| n.to_string()).collect();
        // Nenhuma palavra some (o fim) nem sai duas vezes (corte no meio dela).
        assert_eq!(text, said.join(" "));
    }

    #[test]
    fn the_wav_of_comando_tts_reaches_the_screen_as_it_was_written() {
        let cfg = test_config("float");
        std::fs::create_dir_all(&cfg.conf_dir).unwrap();
        std::fs::create_dir_all(&cfg.data_dir).unwrap();
        // Um WAV float de 32 bits, que quem toca decodifica e `parse_wav` recusa.
        let mut wav = encode_wav(&[0.1; 800], 16_000);
        wav[20] = 3;
        wav[34] = 32;
        let fixture = cfg.data_dir.join("float.wav");
        std::fs::write(&fixture, &wav).unwrap();
        #[cfg(windows)]
        let script = {
            let p = cfg.data_dir.join("fake-tts.cmd");
            let body = format!("@copy /y \"{}\" \"%~1\" >nul\r\n", fixture.display());
            std::fs::write(&p, body).unwrap();
            p
        };
        #[cfg(not(windows))]
        let script = {
            let p = cfg.data_dir.join("fake-tts.sh");
            let body = format!(
                "#!/bin/sh\ncat >/dev/null\ncp '{}' \"$1\"\n",
                fixture.display()
            );
            std::fs::write(&p, body).unwrap();
            p
        };
        let cmd = run_script(&script);
        std::fs::write(
            cfg.conf_dir.join("config.toml"),
            format!("[voz]\ncomando_tts = [{cmd}, \"{{wav}}\"]\n"),
        )
        .unwrap();
        let (wavs, result) = spoken(&cfg, "Feito.");
        assert_eq!(result, Ok(()));
        assert_eq!(wavs, vec![(base64_encode(&wav), false)]);
        let _ = std::fs::remove_dir_all(&cfg.data_dir);
        let _ = std::fs::remove_dir_all(&cfg.conf_dir);
    }

    /// O que `speak` manda à tela, e como acabou.
    fn spoken(cfg: &Config, text: &str) -> (Vec<(String, bool)>, Result<(), String>) {
        let mut wavs = Vec::new();
        let result = speak(
            cfg,
            text,
            None,
            None,
            || true,
            |wav, more| wavs.push((wav, more)),
        );
        (wavs, result)
    }

    #[test]
    fn each_chunk_goes_out_before_the_next_and_a_stop_gives_up() {
        use std::cell::{Cell, RefCell};
        let log = RefCell::new(Vec::new());
        let synth = |chunk: &str| {
            log.borrow_mut().push(format!("sintetiza {chunk}"));
            Ok(Vec::new())
        };
        let alive = Cell::new(true);
        speak_chunks(
            &["um", "dois", "três"],
            || alive.get(),
            synth,
            |_, more| {
                log.borrow_mut().push(format!("manda (mais: {more})"));
                // «Parar» chega enquanto o segundo trecho toca.
                alive.set(log.borrow().len() < 4);
            },
        )
        .unwrap();
        assert_eq!(
            log.into_inner(),
            [
                "sintetiza um",
                "manda (mais: true)",
                "sintetiza dois",
                "manda (mais: true)"
            ]
        );
    }

    #[test]
    fn a_dictation_with_no_pause_keeps_every_sample() {
        let pcm = vec![0.5f32; 100 * 16_000];
        let chunks = split_at_silence(&pcm);
        assert!(chunks.iter().all(|c| c.len() <= STT_CHUNK_SAMPLES));
        assert_eq!(chunks.iter().map(|c| c.len()).sum::<usize>(), pcm.len());
    }

    /// `secs` de ruído constante a 16 kHz (um gerador congruente, sem relógio nem sorteio).
    fn noise(secs: usize, amplitude: f32) -> Vec<f32> {
        let mut x = 12_345u32;
        (0..secs * 16_000)
            .map(|_| {
                x = x.wrapping_mul(1_103_515_245).wrapping_add(12_345);
                amplitude * ((x >> 16) as f32 / 32_768.0 - 1.0)
            })
            .collect()
    }

    /// Uma «palavra»: 0,24 s de onda que ataca na metade do volume e sobe, como uma sílaba, e a
    /// pausa. Volume sempre igual é o que o filtro toma por ruído.
    fn word(volume: f32) -> Vec<f32> {
        let mut w: Vec<f32> = (0..3_840)
            .map(|i| {
                let v = if i < 960 { volume * 0.5 } else { volume };
                if i % 40 < 20 { v } else { -v }
            })
            .collect();
        w.resize(4_800, 0.0);
        w
    }

    /// Ruído grave (de ventilador): o chiado passado por um filtro de um polo.
    fn fan(secs: usize, amplitude: f32) -> Vec<f32> {
        let mut last = 0.0;
        noise(secs, amplitude * 4.0)
            .into_iter()
            .map(|s| {
                last = 0.95 * last + 0.05 * s;
                last
            })
            .collect()
    }

    /// Quantas amostras chegaram ao motor, e o texto do ditado com um motor que sempre «ouve» algo.
    fn dictate(pcm: &[f32], heard: &str) -> (usize, String) {
        let mut samples = 0;
        let text = transcribe_in_chunks(pcm, |chunk| {
            samples += chunk.len();
            Ok(heard.to_string())
        })
        .unwrap();
        (samples, text)
    }

    #[test]
    fn silence_and_noise_never_reach_the_engine() {
        let invented = "frase inventada";
        let nothing = (0, String::new());
        assert_eq!(dictate(&vec![0.0; 70 * 16_000], invented), nothing);
        assert_eq!(
            dictate(&noise(70, 0.001), invented),
            nothing,
            "chiado baixo"
        );
        assert_eq!(dictate(&noise(70, 0.05), invented), nothing, "ventilador");
        // Estalos (30 ms) de meio em meio segundo sobre o silêncio.
        let mut clicks = vec![0.0f32; 20 * 16_000];
        for at in (0..clicks.len()).step_by(8_000) {
            clicks[at..at + 480].fill(0.5);
        }
        assert_eq!(dictate(&clicks, invented), nothing, "estalos");
    }

    #[test]
    fn noise_after_a_muted_microphone_never_reaches_the_engine() {
        let nothing = (0, String::new());
        for secs in [1, 2, 5, 70] {
            for amplitude in [0.001, 0.005, 0.05] {
                for (kind, after) in [
                    ("chiado", noise(secs, amplitude)),
                    ("ventilador", fan(secs, amplitude)),
                ] {
                    // O fone sem fio abre mudo, e só depois vem o ruído da sala.
                    let pcm = [vec![0.0; 8_000], after].concat();
                    let got = dictate(&pcm, "A");
                    assert_eq!(got, nothing, "{kind} de {secs} s a {amplitude}");
                }
            }
        }
    }

    #[test]
    fn speech_just_above_the_noise_survives_a_muted_opening() {
        // Microfone mudo, ruído da sala e uma voz só um pouco acima dele.
        let mut room = noise(3, 0.01);
        let said = [word(0.012), word(0.012), word(0.012)].concat();
        for (s, w) in room[16_000..].iter_mut().zip(&said) {
            *s += w;
        }
        let (samples, text) = dictate(&[vec![0.0; 8_000], room].concat(), "oi");
        assert_eq!(text, "oi");
        assert!(samples >= said.len(), "{samples}");
    }

    #[test]
    fn a_steady_voice_over_noise_reaches_the_engine() {
        // «Não, não, não»: volume quase igual do começo ao fim, com o ventilador ligado.
        let mut pcm = noise(3, 0.01);
        for (i, s) in pcm[16_000..32_000].iter_mut().enumerate() {
            *s += if i % 40 < 20 { 0.03 } else { -0.03 };
        }
        assert_eq!(dictate(&pcm, "oi").1, "oi");
    }

    #[test]
    fn a_minute_of_quiet_between_two_dictations_stays_out() {
        let pcm: Vec<f32> = [word(0.2), word(0.2), noise(60, 0.001), word(0.2)].concat();
        let (samples, text) = dictate(&pcm, "fala");
        // As três palavras e a folga nas pontas, não o minuto calado.
        assert!((3 * 3_200..5 * 16_000).contains(&samples), "{samples}");
        // Cada lado do silêncio vai sozinho ao motor: junto, um motor pode largar o segundo.
        assert_eq!(text, "fala fala");
    }

    #[test]
    fn quiet_speech_still_reaches_the_engine() {
        // Fala a -48 dBFS numa sala quase muda, e fala baixa sobre um ruído bem mais fraco que ela.
        // O primeiro é o microfone com o ganho quase no chão (-62 dBFS).
        for (volume, room) in [(0.0008, 0.0), (0.004, 0.0), (0.004, 0.0005), (0.03, 0.01)] {
            let mut pcm = noise(3, room);
            let said = [word(volume), word(volume), word(volume)].concat();
            for (s, w) in pcm[16_000..].iter_mut().zip(&said) {
                *s += w;
            }
            let (samples, text) = dictate(&pcm, "oi");
            assert_eq!(text, "oi", "volume {volume}, sala {room}");
            assert!(samples >= said.len(), "volume {volume}: {samples}");
        }
    }

    #[test]
    fn a_faint_voice_keeps_its_faint_ending() {
        // Pico a -50 dBFS e um fim de frase 16 dB abaixo dele, por 3 s.
        let pcm = [
            vec![0.0; 16_000],
            word(0.003),
            word(0.003),
            [word(0.0005), word(0.0005)].concat().repeat(5),
            vec![0.0; 16_000],
        ]
        .concat();
        let (samples, text) = dictate(&pcm, "oi");
        assert_eq!(text, "oi");
        assert!(samples >= pcm.len() - 16_000, "{samples} de {}", pcm.len());
    }

    #[test]
    fn sound_notes_never_enter_the_text() {
        let pcm = word(0.2);
        let text = |heard| dictate(&pcm, heard).1;
        assert_eq!(text("[Música] oi [SOM DE FUNDO]"), "oi");
        assert_eq!(text("[Música]"), "");
        assert_eq!(text("(música) *risos*"), "");
        assert_eq!(text("♪ ♪"), "");
        // Anotação que o modelo não fechou.
        assert_eq!(text("[conversão"), "");
        assert_eq!(text("oi [Som de descobre"), "oi");
        // O «A» e o «Uh» sozinhos são o que o modelo escreve sobre um ruído; dentro de uma frase, ficam.
        assert_eq!(text("A"), "");
        assert_eq!(text("Uh uh."), "");
        assert_eq!(text("Ah, entendi"), "Ah, entendi");
        assert_eq!(text("A nota saiu"), "A nota saiu");
        assert_eq!(
            text("o cartão (o de ontem) passou"),
            "o cartão (o de ontem) passou"
        );
    }

    #[test]
    fn leftovers_of_a_broken_download_are_removed_under_the_lock() {
        let cfg = test_config("sobras");
        let base = models_dir(&cfg);
        fake_engines(&base).unwrap();
        let leftovers = [base.join(".parakeet.tmp-4242"), base.join(".runtime.tmp-7")];
        for dir in &leftovers {
            std::fs::create_dir_all(dir.join("out")).unwrap();
            std::fs::write(dir.join("archive.tar.bz2"), b"meio arquivo").unwrap();
        }
        // Pastas do operador, parecidas com as do leme: ficam sempre.
        let theirs = [
            ".meu.tmp-guardado",
            ".parakeet.tmp-copia",
            ".parakeet.tmp-",
            ".runtime.tmp-7b",
            "parakeet.tmp-7",
        ]
        .map(|name| base.join(name));
        for dir in &theirs {
            std::fs::create_dir_all(dir).unwrap();
        }
        // Com a trava em outra mão, são de um download em andamento: ficam.
        let lock = std::fs::File::create(base.join(".lock")).unwrap();
        lock.try_lock().unwrap();
        download_models(&cfg, |_| {});
        assert!(leftovers.iter().all(|d| d.exists()));
        unlock(lock);
        download_models(&cfg, |_| {});
        assert!(leftovers.iter().all(|d| !d.exists()));
        assert!(theirs.iter().all(|d| d.exists()));
        assert!(find_parakeet(&base).is_some() && base.join(".lock").exists());
        let _ = std::fs::remove_dir_all(&cfg.data_dir);
    }

    #[test]
    fn the_status_is_read_from_the_disk_at_each_call() {
        let cfg = test_config("disco");
        let base = models_dir(&cfg);
        let missing_all = status(&cfg);
        assert!(!missing_all.stt_ready && !missing_all.tts_local_ready);
        let runtime = runtime_archive().map_or(0, |(_, _, bytes)| bytes);
        assert_eq!(
            missing_all.total,
            runtime + PARAKEET_BYTES + SUPERTONIC_BYTES
        );
        // Instalado por fora (o terminal) com o app aberto.
        fake_engines(&base).unwrap();
        let installed = status(&cfg);
        assert!(installed.stt_ready && installed.tts_local_ready);
        assert_eq!(installed.total, 0);
        // A pasta apagada com o app aberto.
        std::fs::remove_dir_all(&base).unwrap();
        assert!(!status(&cfg).stt_ready);
        let _ = std::fs::remove_dir_all(&cfg.data_dir);
    }

    #[test]
    fn a_download_cut_in_the_middle_is_not_an_installed_engine() {
        let cfg = test_config("metade");
        let base = models_dir(&cfg);
        for sub in ["runtime", "parakeet", "supertonic"] {
            let out = base.join(format!(".{sub}.tmp-4242")).join("out");
            fake_engines(&out).unwrap();
        }
        let st = status(&cfg);
        assert!(!st.stt_ready && !st.tts_local_ready, "{st:?}");
        let _ = std::fs::remove_dir_all(&cfg.data_dir);
    }

    #[cfg(unix)]
    #[test]
    fn a_download_that_fails_leaves_no_working_folder() {
        let cfg = test_config("falhou");
        let base = models_dir(&cfg);
        std::fs::create_dir_all(&base).unwrap();
        let file = cfg.data_dir.join("outro.tar.bz2");
        std::fs::write(&file, b"nao e um runtime de verdade").unwrap();
        let part = Part {
            sub: "runtime",
            label: "teste",
            url: format!("file://{}", file.display()),
            sha256: "0000000000000000000000000000000000000000000000000000000000000000",
            bytes: 27,
        };
        let staging = base.join(".runtime.tmp-1");
        let err = get(&base, &part, &staging, |_, _| {}).expect_err("hash errado");
        assert!(err.detail.contains("não é o esperado"), "{}", err.detail);
        assert!(!staging.exists(), "a pasta de trabalho é apagada");
        assert!(!base.join("runtime").exists(), "nada é instalado");
        let _ = std::fs::remove_dir_all(&cfg.data_dir);
    }

    #[test]
    fn a_leftover_demo_variable_does_not_fake_the_real_folder() {
        let cfg = test_config("fora-do-demo");
        let base = models_dir(&cfg);
        let demo = cfg.data_dir.with_file_name("demo");
        std::fs::create_dir_all(&base).unwrap();
        std::fs::create_dir_all(&demo).unwrap();
        assert!(inside(&base, cfg.data_dir.parent().unwrap()));
        assert!(!inside(&base, &demo), "outra pasta de demo");
        assert!(!inside(&base, Path::new("")));
        let _ = std::fs::remove_dir_all(cfg.data_dir.parent().unwrap());
    }

    #[cfg(unix)]
    #[test]
    fn closing_the_leme_kills_the_download_in_progress() {
        let base = test_config("fechando").data_dir;
        set_live(&base, |l| l.stop = true);
        let started = std::time::Instant::now();
        let out = run(&base, std::process::Command::new("sleep").arg("30"), || {}).unwrap();
        assert!(!out.status.success());
        assert!(started.elapsed() < Duration::from_secs(10));
    }

    #[test]
    fn demo_wav_is_valid_16khz_pcm() {
        let wav = synth_demo_wav();
        let (sr, samples) = parse_wav(&wav).unwrap();
        assert_eq!(sr, 16_000);
        assert_eq!(samples.len(), 2400);
    }

    fn test_config(tag: &str) -> Config {
        let root = std::env::temp_dir().join(format!("leme-audio-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        Config {
            backend: crate::config::Backend::Claude,
            claude_dir: root.join("claude"),
            agy_dir: root.join("agy"),
            agy_dir_set: false,
            data_dir: root.join("data"),
            conf_dir: root.join("conf"),
            rank: crate::recall::Rank {
                s_days: 14.0,
                floor: 0.9,
            },
            tz_hours: 0,
            repos: Vec::new(),
            extractor: crate::entities::Extractor::new(&toml::Table::new(), &[], &root).unwrap(),
            model: "sonnet".into(),
            effort: "low".into(),
            deep: crate::config::Deep::default(),
            strong: crate::config::Strong::default(),
            tasks: Vec::new(),
            cards: crate::config::Cards::default(),
            links: Vec::new(),
        }
    }

    /// Prova opcional (ignorada por padrão porque depende dos modelos baixados em `LEME_TEST_MODELS`):
    /// exercita o carregador dinâmico zero-crate do `sherpa-onnx` em áudio real em `pt-BR`.
    #[test]
    #[ignore]
    fn real_sherpa_dynamic_pt_br_round_trip() {
        let base = PathBuf::from(
            std::env::var("LEME_TEST_MODELS").expect("defina LEME_TEST_MODELS com os modelos"),
        );
        let sentence = "Qual é o estado do pedido de frete hoje de manhã?";
        let (samples, sr) = real_speech(&base, sentence);
        assert!(sr >= 16_000 && samples.len() > sr as usize);
        let pcm16k = resample_linear(&samples, sr, 16_000);
        let text = sherpa::transcribe(&base, &pcm16k, None).expect("transcribe");
        let low = text.to_lowercase();
        assert!(
            low.contains("estado") && low.contains("pedido"),
            "transcrição inesperada: {text:?}"
        );
    }

    /// Com os nomes que o leme conhece, o motor acerta o termo que sozinho ele troca («pool request»).
    #[test]
    #[ignore]
    fn real_sherpa_hears_the_names_leme_knows() {
        let base = PathBuf::from(
            std::env::var("LEME_TEST_MODELS").expect("defina LEME_TEST_MODELS com os modelos"),
        );
        let mut pcm16k = Vec::new();
        sherpa::speak(&base, 6, 1.0, |synth| {
            let (samples, sr) =
                synth("Cria uma branch nova, faz o commit e sobe um pull request em draft.")?;
            pcm16k = resample_linear(&samples, sr, 16_000);
            Ok(())
        })
        .unwrap();
        let cfg = test_config("nomes");
        let names = names_file(&cfg, &spoken_names([])).unwrap();
        let hear = |names| sherpa::transcribe(&base, &pcm16k, names).unwrap();
        let (plain, named) = (hear(None), hear(Some(&names.path)));
        println!("sem os nomes: {plain:?}\ncom os nomes: {named:?}");
        assert!(!plain.contains("pull request") && named.contains("pull request"));
        let _ = std::fs::remove_dir_all(&cfg.data_dir);
    }

    fn real_speech(base: &Path, text: &str) -> (Vec<f32>, u32) {
        let mut got = (Vec::new(), 0);
        sherpa::speak(base, 0, 1.0, |synth| {
            got = synth(text)?;
            Ok(())
        })
        .expect("speak");
        got
    }

    /// A mesma prova com um ditado de mais de 30 s: a última frase tem de sair.
    #[test]
    #[ignore]
    fn real_sherpa_long_dictation_keeps_the_last_sentence() {
        let base = PathBuf::from(
            std::env::var("LEME_TEST_MODELS").expect("defina LEME_TEST_MODELS com os modelos"),
        );
        let request = "Quero que você revise o pedido de frete desta semana. \
            Primeiro, confira quais notas ainda não foram lançadas. \
            Depois, compare o valor de cada uma com a tabela da transportadora. \
            Separe em uma lista as que passaram do combinado. \
            Em seguida, escreva um resumo curto para o time financeiro. \
            Inclua o total por filial e o nome de quem aprovou. \
            Se faltar alguma informação, pergunte antes de continuar. \
            Não envie nada para fora sem eu ver o texto. \
            Depois disso, ligue o relatório ao cartão do projeto. \
            E por último, não apague o banco de dados.";
        let mut pcm16k = Vec::new();
        for sentence in request.split_inclusive(['.', '?']) {
            let (samples, sr) = real_speech(&base, sentence.trim());
            pcm16k.extend(resample_linear(&samples, sr, 16_000));
            pcm16k.resize(pcm16k.len() + 8_000, 0.0); // meio segundo de pausa
        }
        let seconds = pcm16k.len() / 16_000;
        let text = sherpa::transcribe(&base, &pcm16k, None).expect("transcribe");
        println!("{seconds} s de ditado: {text}");
        assert!(seconds > 30, "{seconds} s não passa do limite");
        assert!(text.to_lowercase().contains("banco de dados"), "{text}");
    }

    /// Silêncio e ruído não viram texto, e fala em volume baixo continua saindo, no motor real.
    #[test]
    #[ignore]
    fn real_sherpa_silence_stays_silent_and_quiet_speech_comes_out() {
        let base = PathBuf::from(
            std::env::var("LEME_TEST_MODELS").expect("defina LEME_TEST_MODELS com os modelos"),
        );
        let say = |text: &str| {
            let (samples, sr) = real_speech(&base, text);
            resample_linear(&samples, sr, 16_000)
        };
        // O nível do quadro de 30 ms mais forte, em dBFS, e o áudio levado a esse nível em 16 bits.
        let peak = |pcm: &[f32]| {
            let rms = |f: &[f32]| (f.iter().map(|s| s * s).sum::<f32>() / f.len() as f32).sqrt();
            20.0 * pcm.chunks(480).map(rms).fold(0.0, f32::max).log10()
        };
        let at = |pcm: &[f32], dbfs: f32| {
            let gain = 10f32.powf((dbfs - peak(pcm)) / 20.0);
            let scaled: Vec<f32> = pcm.iter().map(|s| s * gain).collect();
            parse_wav(&encode_wav(&scaled, 16_000)).unwrap().1
        };
        let text = |pcm: &[f32]| sherpa::transcribe(&base, pcm, None).expect("transcribe");
        let mut failed = Vec::new();
        let mut check = |name: String, got: String, ok: bool| {
            println!("{name}: {got:?}");
            if !ok {
                failed.push(name);
            }
        };

        for (name, pcm) in [
            ("70 s de silêncio", vec![0.0; 70 * 16_000]),
            ("70 s de chiado", noise(70, 0.005)),
            ("70 s de chiado alto", noise(70, 0.05)),
            ("70 s de ruído de ventilador", fan(70, 0.05)),
            ("5 s de silêncio", vec![0.0; 5 * 16_000]),
        ] {
            let got = text(&pcm);
            check(name.into(), got.clone(), got.is_empty());
        }

        let frete = say("Qual é o estado do pedido de frete hoje de manhã?");
        // Nada cortado: o filtro entrega a frase de ponta a ponta (menos meio segundo de sobra do
        // sintetizador). O texto é por conta do modelo, que troca palavra entre uma voz e outra.
        let whole = |got: &str| {
            got.to_lowercase().contains("estado") && got.split_whitespace().count() >= 9
        };
        for dbfs in [-20.0, -35.0, -45.0, -50.0] {
            let pcm = at(&frete, dbfs);
            let regions = speech_regions(&pcm);
            let kept =
                matches!(&regions[..], [r] if r.start <= 8_000 && r.end + 8_000 >= pcm.len());
            let got = text(&pcm);
            let ok = kept && whole(&got);
            check(
                format!("fala com pico a {dbfs} dBFS, {regions:?} de {}", pcm.len()),
                got,
                ok,
            );
        }
        let mut noisy = fan(5, 0.02);
        noisy.resize(noisy.len().max(frete.len() + 16_000), 0.0);
        for (s, v) in noisy[16_000..].iter_mut().zip(at(&frete, -20.0)) {
            *s += v;
        }
        let got = text(&noisy);
        let ok = whole(&got);
        check("fala sobre ruído de ventilador".into(), got, ok);

        // O microfone que abre mudo e depois só tem ruído.
        for secs in [0.3f32, 0.6, 1.4, 1.8, 2.3, 5.0, 20.0] {
            for amplitude in [0.002, 0.01, 0.05] {
                for (kind, mut after) in [
                    ("chiado", noise(20, amplitude)),
                    ("ventilador", fan(20, amplitude)),
                ] {
                    after.truncate((secs * 16_000.0) as usize);
                    let got = text(&[vec![0.0; 8_000], after].concat());
                    let ok = got.is_empty();
                    check(format!("mudo e {kind} {amplitude} por {secs} s"), got, ok);
                }
            }
        }
        // Fala curta e sem pausa, de volume parecido, com ruído ao fundo.
        for phrase in ["Não, não, não.", "Não vai não."] {
            let voice = at(&say(phrase), -20.0);
            for (kind, mut room) in [("ventilador", fan(20, 0.05)), ("chiado", noise(20, 0.05))] {
                for below in [6.0, 10.0, 15.0] {
                    let rms = (room.iter().map(|s| s * s).sum::<f32>() / room.len() as f32).sqrt();
                    let gain = 10f32.powf((-20.0 - below) / 20.0) / rms;
                    room.iter_mut().for_each(|s| *s *= gain);
                    let mut pcm = room[..voice.len() + 32_000].to_vec();
                    for (s, v) in pcm[16_000..].iter_mut().zip(&voice) {
                        *s += v;
                    }
                    // Só se cobra que o filtro entregue: com o ruído quase na altura da voz, o modelo não tem certeza e
                    // pode não escrever nada.
                    let kept = !speech_regions(&pcm).is_empty();
                    check(
                        format!("{phrase} com {kind} {below} dB abaixo"),
                        text(&pcm),
                        kept,
                    );
                }
            }
        }
        // Voz muito baixa, com o ganho do microfone quase no chão: aqui só se cobra que o filtro
        // entregue o áudio. O que o modelo escreve nesse volume varia (um «Sim» já saiu «A»).
        let yes = say("Sim.");
        for (name, pcm) in [("frase", &frete), ("sim", &yes)] {
            for dbfs in [-56.0, -57.0] {
                let quiet = at(pcm, dbfs);
                let kept = !speech_regions(&quiet).is_empty();
                check(format!("{name} com pico a {dbfs} dBFS"), text(&quiet), kept);
            }
        }

        let bank = say("E por último, não apague o banco de dados.");
        for (name, quiet) in [
            ("silêncio", vec![0.0; 60 * 16_000]),
            ("chiado", noise(60, 0.003)),
        ] {
            let got = text(&[at(&frete, -20.0), quiet, at(&bank, -30.0)].concat());
            let low = got.to_lowercase();
            let ok = low.contains("pedido")
                && low.contains("banco de dados")
                && !got.contains('[')
                && got.split_whitespace().count() <= 22;
            check(format!("duas falas com 60 s de {name} entre elas"), got, ok);
        }
        assert!(failed.is_empty(), "falharam: {failed:?}");
    }
}
