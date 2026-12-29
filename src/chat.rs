//! O motor da conversa, sem tela: a rota antes da resposta, os passos de ferramenta dobrados numa
//! linha, os cartões de proposta, as linhas de evento e os comandos sem token (`/frente`, `/mover`,
//! `/por-que`, `/custo`, `/hoje`, `/clear`) e o `/fundo`, que manda a pergunta com a ordem de
//! aprofundar. Roda numa thread (`core`): recebe `In` e manda `Out`, que a TUI desenha no terminal e
//! o `leme serve` manda ao app. Os dois tipos vão para o app pelo ts-rs.
//!
//! O que vai para a tela também vai para `tela.jsonl` (`Screen`), e ao subir o motor reenvia a
//! conversa desde o último `/clear` (`saved`): fechar e reabrir o leme não apaga a tela.

use crate::agenda::{self, Scheduled};
use crate::agents;
use crate::brain::{self, Brain, Event, Pool, TurnOut};
use crate::config::Config;
use crate::db::Log;
use crate::fronts::{self, slug};
use crate::images::{self, Pasted};
use crate::memory::{self, Memo, Memory};
use crate::requests::{self, Asking};
use crate::router::{self, Route, Why};
use crate::rules::{Rule, RuleChange};
use crate::settings::{self, Settings};
use crate::tasks::{self, Seen, Task};
use crate::worker;
use crate::{
    Res, actions, cards, check, context, db, first, ingest, merge, order, redact, release,
    research, slack, time, trust, watch,
};
use rusqlite::{Connection, params};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::fs::File;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, TryRecvError};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Ctrl+C, `/parar` ou o botão de parar com um turno rodando: o cérebro recebe o interrupt
/// documentado, e o trabalhador que estiver rodando (o `aprofundar`), o pedido de parar. Quem liga é
/// a tela, sem passar pela fila do motor (que está presa no turno).
pub static STOP: AtomicBool = AtomicBool::new(false);
/// O leme está fechando (o app saiu): os turnos param, mas os pedidos ficam para quando ele abrir.
pub static CLOSING: AtomicBool = AtomicBool::new(false);
/// Do 3º turno em diante, o começo do turno só escreve a última resposta e a mensagem nova (fase 0:
/// ~20 tokens além delas). Bem mais que isso é o prefixo inteiro de novo.
const CACHE_ALERT: i64 = 4_000;
const WATCH_EVERY: Duration = Duration::from_secs(5 * 60);
/// Sem rede, o vigia olha mais vezes: é a primeira olhada que dá certo que diz que ela voltou.
pub const OFFLINE_EVERY: Duration = Duration::from_secs(20);
/// O último turno falhou por falta de rede, e nada deu certo depois (`Chat::network`).
static OFFLINE: AtomicBool = AtomicBool::new(false);
/// Parado, o motor olha o banco por eventos novos (os vigias gravam de outra thread).
const EVENTS_EVERY: Duration = Duration::from_secs(1);
/// Com a conversa de um trabalho aberta, de quanto em quanto tempo se lê o que ele disse de novo.
const LISTEN_EVERY: Duration = Duration::from_millis(250);
/// Depois de falar com um trabalho na conversa dele, por quanto tempo a resposta não vira também uma
/// linha na conversa principal.
const TALKING_MS: i64 = 2 * 60_000;
/// Logo depois de uma decisão, ou de um cartão chegar, mudar ou voltar para perto, a tecla não decide:
/// é o segundo Enter do mesmo gesto, ou o de um cartão que o operador ainda não leu.
const ENTER_GUARD: Duration = Duration::from_millis(1000);
/// De quanto em quanto o motor olha os turnos que terminaram e o `STOP`, entre uma entrada e outra.
const TICK: Duration = Duration::from_millis(50);
/// A conversa da tela, na pasta de dados: o que a tela mostrou, para mostrar de novo ao reabrir.
pub const SCREEN: &str = "tela.jsonl";
/// Ao reabrir, a tela volta com no máximo esta quantidade de mensagens do operador (e o que veio
/// depois de cada uma).
const KEEP: usize = 200;

/// O que o `/fundo` acrescenta à mensagem: a ordem de aprofundar, que vem do operador.
const FUNDO: &str = "[leme · /fundo: o operador pediu para aprofundar. Chame mcp__leme__aprofundar \
                     com a pergunta e o contexto: a pesquisa roda fora da conversa, na barra, e o \
                     resultado chega numa próxima mensagem.]";

/// O pedido que o cérebro já lia quando o leme fechou.
const HALFWAY: &str = "\n\n[leme · este pedido parou no meio, com você já nele (o leme fechou, ou houve uma \
                       falha): antes de refazer, confira o que já foi feito.]";

/// O fim do turno que a rede cortou depois de ele pedir uma ação: a mensagem não vai de novo sozinha.
const HALF_DONE: &str = "a rede caiu no meio, e o leme já tinha começado uma ação deste pedido. Confira o que \
                         foi feito antes de tentar de novo";
/// O recibo dela.
const CUT_OFF: &str = "a rede caiu no meio";

/// Na mensagem seguinte a um turno que pensou a fundo (`brain::THINK`): o turno começa no modelo da
/// frente, e o cérebro decide se o fio continua difícil.
const THOUGHT: &str = "[leme · o turno anterior desta frente pensou a fundo. Se esta mensagem segue \
                       o mesmo fio difícil (o erro do que você escreveu, um ajuste na mesma consulta \
                       ou no mesmo código), chame mcp__leme__pensar_fundo antes de responder; se é \
                       simples, responda sem ele]";

const HELP: &str =
    "/frente [nome]   lista as frentes, ou passa a falar com uma (cria o cartão se não existe)
/mover <frente>  reenvia a última mensagem para outra frente (a linha da rota oferece voltar)
/fundo <pergunta> começa uma pesquisa, que roda na barra fora da conversa
/parar [id]      para os turnos rodando e as pesquisas deste leme; com o id, só aquela tarefa
/abrir <id>      abre a conversa de uma tarefa (o resultado, a pergunta a responder, ou, rodando, o que
                 dizer a ela na próxima pausa); /frente volta
/tarefas [id]    as tarefas do leme, como na barra; com o id (ou parte do nome), o detalhe
/agenda          as ordens agendadas e os lembretes; /cancelar <id> tira uma
/por-que         o que foi junto com a última mensagem
/custo           quanto custou hoje (com os trabalhos) e nesta conversa
/hoje            o que aconteceu hoje, por frente
/clear           limpa a tela; o leme continua lembrando da conversa
/sair            sai (como Ctrl+D com a linha vazia)
teclas: Shift+Enter, Alt+Enter ou \\ e Enter quebram a linha · ↑↓ histórico · Ctrl+R busca
        PgUp/PgDn rolam · Ctrl+C interrompe; parado, pede para sair · Esc cancela";

/// Onde o `cargo test` grava os tipos do protocolo para o app, a partir de `bindings/` na raiz do
/// pacote (o ts-rs resolve de lá, de qualquer pasta onde o teste rode). Os ids e os milissegundos
/// viram `number`: cabem em 2^53.
/// O `modelo` e o `esforco` soltos de um `config.toml` antigo não valem mais para a conversa: o
/// operador que os tinha fica sabendo, em vez de achar que mudou o modelo.
fn old_keys(cfg: &Config) -> Option<String> {
    let text = std::fs::read_to_string(cfg.conf_dir.join("config.toml")).ok()?;
    let table: toml::Table = text.parse().ok()?;
    let found: Vec<&str> = ["modelo", "esforco"]
        .into_iter()
        .filter(|k| table.contains_key(*k))
        .collect();
    let agy = match cfg.backend {
        crate::config::Backend::Agy => "_agy",
        crate::config::Backend::Claude => "",
    };
    (!found.is_empty()).then(|| {
        format!(
            "o config.toml tem «{}», que não vale mais para a conversa: use modelo_sessao{agy} e esforco_sessao{agy}",
            found.join("» e «")
        )
    })
}

#[cfg(test)]
pub(crate) const PROTOCOL: &str = "../app/src/protocol/";

/// O peso de uma nota, para a tela escolher o estilo.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export, export_to = PROTOCOL))]
#[serde(rename_all = "lowercase")]
pub enum Level {
    Text,
    /// Rota, passos, avisos do núcleo.
    Dim,
    Warn,
    /// A abertura do leme: na tela, uma linha que separa a conversa de antes da de agora.
    Rule,
}

pub use crate::actions::Link;

/// O que o cartão deixa o operador trocar antes do Enter: o rótulo do botão, a tecla e o que pedir.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export, export_to = PROTOCOL))]
pub struct Swap {
    pub label: String,
    pub key: String,
    pub hint: String,
}

/// O que o motor manda para a tela, na ordem em que acontece. Também é o que `tela.jsonl` guarda e
/// lê de volta ao reabrir: um campo novo leva `#[serde(default)]`, para as linhas antigas continuarem
/// lidas (a que não se lê fica fora da tela).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export, export_to = PROTOCOL))]
#[serde(tag = "t", rename_all = "lowercase")]
// Um `Out` vive o tempo de ir à tela ou ao arquivo: o `Task` grande no meio não pesa em lugar nenhum.
#[allow(clippy::large_enum_variant)]
pub enum Out {
    /// A linha do operador, como ele a mandou, e as imagens dela pelo id (`images.rs`).
    Mine {
        text: String,
        #[serde(default)]
        images: Vec<String>,
        /// O uuid da mensagem: é por ele que a tela acha a que espera o operador (`Asking`).
        #[serde(default)]
        #[cfg_attr(test, ts(optional))]
        id: Option<String>,
        /// O trabalho ou a pesquisa da ficha em que ela foi escrita; vazio, a conversa principal.
        #[serde(default)]
        ws: String,
    },
    /// A frente da mensagem, antes da resposta. `back` é a frente de onde a conversa saiu quando o
    /// roteador (ou o cérebro) a trocou sozinho: a tela oferece «voltar para <back>» (`/mover`).
    Route {
        ws: String,
        why: String,
        line: String,
        #[serde(default)]
        back: Option<String>,
    },
    /// A que mensagem (`Mine::id`) responde o que vem a seguir da frente `ws`: no começo do turno, e quando
    /// ele lê outra no meio. Nulo: a nenhuma (a volta de uma análise). Com ela, a tela põe cada resposta
    /// embaixo da mensagem dela, também com várias ao mesmo tempo.
    Answers {
        ws: String,
        id: Option<String>,
        /// A mensagem vai de novo, porque o turno dela parou no meio: o que ele escreveu sai da conversa e
        /// dá lugar à resposta que vem.
        #[serde(default)]
        again: bool,
    },
    /// Os passos de ferramenta enquanto o turno anda; a próxima linha os substitui. Turnos de frentes
    /// diferentes andam ao mesmo tempo: o `ws` de `Steps`, `Text`, `Partial` e `Done` diz de qual turno
    /// é cada um (vazio nas linhas antigas de `tela.jsonl`).
    Steps {
        #[serde(default)]
        ws: String,
        tools: Vec<String>,
        line: String,
    },
    /// Um bloco de texto do cérebro, inteiro: substitui os `Partial` dele e fica na conversa. Um
    /// turno tem vários quando ele escreve antes de uma ferramenta.
    Text {
        #[serde(default)]
        ws: String,
        text: String,
        /// Só uma frase de andamento antes de uma ferramenta: a tela a mostra mais apagada.
        #[serde(default)]
        brief: bool,
    },
    /// Um pedaço do texto enquanto o cérebro escreve, para somar ao que já veio. O `Text` seguinte
    /// (ou o fim do turno) o substitui; não se grava em `tela.jsonl`.
    Partial {
        #[serde(default)]
        ws: String,
        text: String,
    },
    /// O fim do turno: os passos dobrados, com o tempo e o custo do turno inteiro (o cérebro e os
    /// trabalhadores); `deep`, o passo de cada trabalhador de pesquisa, já contado na linha.
    Done {
        #[serde(default)]
        ws: String,
        /// Cada passo em palavras de trabalho (`said`), até `tasks::MAX_LIST`.
        tools: Vec<String>,
        line: String,
        /// Os passos contados, sem o tempo e o custo: «lembrou 2 · conferiu 1 PR · leu 1 arquivo».
        #[serde(default)]
        work: String,
        secs: f64,
        cost: f64,
        deep: Vec<Deep>,
        /// As lembranças que pesaram na resposta (o que a memória trouxe ao cérebro e os fatos do fim
        /// da mensagem): o «lembrou N» as abre na tela de memória.
        #[serde(default)]
        memory: Vec<Memo>,
        interrupted: bool,
        contaminated: bool,
        error: Option<String>,
    },
    /// O cartão de uma proposta que espera a decisão; de novo, com o mesmo id, depois de editada.
    Proposal {
        #[cfg_attr(test, ts(type = "number"))]
        id: i64,
        /// O uuid da mensagem do operador que o pediu. Sem ele, não se sabe qual foi.
        #[serde(default)]
        from: Option<String>,
        /// A frente que o propôs: com uma tarefa aberta, o cartão de outra frente vai para a principal.
        #[serde(default)]
        ws: String,
        /// Quando nasceu (0: não se sabe): um que não é de agora diz de quando é.
        #[serde(default)]
        #[cfg_attr(test, ts(type = "number"))]
        at: i64,
        kind: String,
        title: String,
        tier: String,
        to: String,
        text: String,
        /// Mensagem do Slack: o texto como o conector o recebe, que o cartão mostra formatado.
        #[serde(default)]
        sent: Option<String>,
        rationale: String,
        contaminated: bool,
        needs_enter: bool,
        lines: Vec<String>,
        /// T3: o nome que o operador digita para aprovar.
        confirm: Option<String>,
        /// Card: o outro quadro que serviria, para trocar com um clique.
        #[serde(default)]
        alt: Option<String>,
        /// Card: os quadros para trocar com um clique (`Choice::Board`): o de agora primeiro, a alternativa
        /// e aqueles em que o operador já criou card. Só no cartão que espera.
        #[serde(default)]
        boards: Vec<String>,
        /// O cartão de liberar uma pasta também aceita «só desta vez» (`Choice::Once`).
        #[serde(default)]
        once: bool,
        /// Merge: o que o leme conferiu no PR («CI verde», «1 aprovação», «sem conflito»).
        #[serde(default)]
        checks: Vec<String>,
        /// Os identificadores do destino (o canal e o fio), que o cartão só mostra se pedirem.
        #[serde(default)]
        detail: Option<String>,
        /// O botão que aprova («Criar»), o que ele diz rodando («Criando…») e o que o cartão diz
        /// quando acabou («Criado»): o app não pergunta o tipo da ação, lê isto.
        #[serde(default)]
        verb: String,
        #[serde(default)]
        doing: String,
        #[serde(default)]
        done: String,
        /// O começo do texto exato (até 2 linhas, cortado dele mesmo) para o cartão recolhido, e se
        /// ele já é o texto inteiro.
        #[serde(default)]
        summary: String,
        #[serde(default)]
        whole: bool,
        /// O aviso que fica à vista no cartão recolhido e no aberto (só o que faz o Enter ser pedido).
        #[serde(default)]
        warn: Option<String>,
        /// O que o operador pode trocar antes do Enter, além do texto (o quadro de um card).
        #[serde(default)]
        swap: Option<Swap>,
        /// O texto se edita antes do Enter.
        #[serde(default)]
        editable: bool,
        /// Dá para cancelar enquanto roda, até a escrita passar pelo portão.
        #[serde(default)]
        cancelable: bool,
        /// O nível dito com palavras («visível a outras pessoas»).
        #[serde(default)]
        tier_label: String,
        /// Dos `checks`, os que são aviso ruim: o núcleo diz qual é, a tela só os pinta.
        #[serde(default)]
        bad: Vec<String>,
        /// O que o resumo esconde («mais 12 linhas, 2 links, menciona @channel»), ao lado do «ver
        /// tudo». Vazio: nada foi cortado.
        #[serde(default)]
        hides: Option<String>,
        /// O rótulo que o botão do link terá depois de feito («quadro» em «Abrir no quadro»), quando o
        /// cérebro o disse ao propor: o modelo escolhe, então o cartão aberto o mostra.
        #[serde(default)]
        opens: Option<String>,
        /// O cartão nasce aberto: um T3, ou um texto cujo escondido menciona todo mundo.
        #[serde(default)]
        open: bool,
        /// As fotos do operador que vão com o pedido, pelo id (`images.rs`).
        #[serde(default)]
        images: Vec<String>,
        /// O que vai junto do pedido para o trabalho entender a cena, em «ver tudo» (`improve.rs`).
        #[serde(default)]
        scene: Option<String>,
    },
    /// A proposta aprovada começou a rodar: o cartão mostra «executando». `cancel`: ainda dá para
    /// cancelar (a escrita não passou pelo portão). Sobrevive a recarregar a tela, que recebe a
    /// conversa de novo.
    Running {
        #[cfg_attr(test, ts(type = "number"))]
        id: i64,
        cancel: bool,
    },
    /// Como a proposta terminou: `feita`, `falhou`, `incerta` (parou onde não se sabe se a escrita
    /// saiu), `recusada`, `retirada` (deixou de valer: o pedido seguiu por outro caminho), `tirada` (o leme
    /// a tirou ou trocou, e o operador pode trazê-la de volta) ou `expirada`. Uma cancelada antes da escrita, ou
    /// que ele trouxe de volta, volta como `Proposal`.
    Decided {
        #[cfg_attr(test, ts(type = "number"))]
        id: i64,
        status: String,
        line: String,
        /// O link do que a ação criou ou enviou (o card, a mensagem, o PR).
        #[serde(default)]
        link: Option<Link>,
        /// Falhou antes de escrever: o cartão oferece «tentar de novo».
        #[serde(default)]
        retry: bool,
        /// A conferência (`Checked`) ainda vem; sem ela, `line` é tudo o que há a dizer.
        #[serde(default)]
        check: bool,
    },
    /// A conferência que chegou depois do «feito»: confere o que foi feito, ou avisa.
    Checked {
        #[cfg_attr(test, ts(type = "number"))]
        id: i64,
        line: String,
        ok: bool,
    },
    /// Um acontecimento visto por um vigia (um merge…), sem pedir nada.
    Event {
        #[cfg_attr(test, ts(type = "number"))]
        id: i64,
        #[cfg_attr(test, ts(type = "number"))]
        at: i64,
        ws: Option<String>,
        kind: String,
        reference: String,
        line: String,
        /// A linha que «abrir» manda ao núcleo (o fim de uma tarefa); sem ela, não há «abrir».
        #[serde(default)]
        open: Option<String>,
        /// O fim de uma ação (card, mensagem, merge): o «abrir» leva ao link do que ela criou.
        #[serde(default)]
        link: Option<Link>,
        /// A tarefa de que o evento fala (o começo, a pergunta, o fim): a conversa põe ali o bloco
        /// vivo dela.
        #[serde(default)]
        task: Option<String>,
        /// O que o «ver» abre, uma linha por item (os PRs que mudaram); vazio, não há «ver».
        #[serde(default)]
        detail: Vec<String>,
        /// O resumo do dia (`kind` «resumo»): o que mudou em cada PR, e desde quando.
        #[serde(default)]
        items: Vec<crate::watch::DayItem>,
        #[serde(default)]
        #[cfg_attr(test, ts(type = "number | null"))]
        since: Option<i64>,
    },
    /// O cérebro guardou na memória o que o operador mandou (`guardar_na_memoria`): a linha
    /// «guardei na memória», com o desfazer, que tira o fato do que vale.
    Remembered {
        ws: String,
        #[cfg_attr(test, ts(type = "number"))]
        id: i64,
        text: String,
    },
    /// Os pedidos que esperam uma decisão do operador (`requests.rs`), de todas as frentes.
    Asking {
        items: Vec<Asking>,
    },
    /// O núcleo recebeu a linha `id` (`In::Line`): o app deixa de a guardar para mandar de novo.
    Got {
        id: String,
    },
    /// As mensagens que esperam o turno da frente delas, na ordem: a tela mostra a fila.
    Queue {
        items: Vec<Queued>,
    },
    /// Comandos, avisos e erros do núcleo.
    Note {
        level: Level,
        text: String,
        /// O trabalho ou a pesquisa da ficha de que ele fala; vazio, a conversa principal.
        #[serde(default)]
        ws: String,
    },
    /// A frente da conversa mudou.
    Front {
        ws: String,
        /// As frentes ligadas a ela no `links.toml`, para os chips.
        links: Vec<Linked>,
        /// A conversa de uma tarefa (`/abrir`): o resultado é o cartão dela, e `/frente` volta.
        #[serde(default)]
        task: Option<Opened>,
    },
    /// A ficha que a tela abriu ao lado (`In::Open`), e de novo quando muda. Sem `task`, ela não abre, e
    /// `note` diz por quê; com os dois, dá para ler, mas não para conversar. Estado: não se grava em
    /// `tela.jsonl`.
    Side {
        id: String,
        task: Option<Opened>,
        note: Option<String>,
    },
    /// O recibo da mensagem `id` do operador (`Mine::id`), que muda enquanto o pedido anda: vale o último.
    Fate {
        id: String,
        /// `respondido`, `trabalho` (uma pesquisa ou uma análise também), `cartao`, `seguido` (foi a um que
        /// já rodava), `agendado`, `espera` (falta o operador decidir), `falhou`, `parado` ou `dispensado`.
        fate: String,
        /// O que falta decidir, em `espera`; quando, em `agendado` («hoje às 17:30»); em `parado`, que ela
        /// nem saiu da fila.
        note: String,
        /// O que nasceu dela, na ordem: o id da tarefa, `proposta:<n>` ou o id na agenda. Vazio: nada, ou
        /// não se sabe o quê.
        to: Vec<String>,
    },
    /// A conversa com o trabalho aberto (na principal ou na ficha), inteira e na ordem (`tasks::talk`): o
    /// que o operador disse e o que ele respondeu. Vem ao abrir e sempre que muda; fica guardada com a
    /// tarefa, fora da `tela.jsonl`.
    Talk {
        id: String,
        items: Vec<tasks::Told>,
    },
    /// Há turno rodando, em qualquer frente: a tela oferece parar. A caixa de mensagem envia do
    /// mesmo jeito.
    Busy {
        busy: bool,
    },
    /// Uma tarefa do painel da direita (`tasks.rs`), nova ou mudada. Estado ao vivo: nunca se grava em
    /// `tela.jsonl`, e o app guarda a última de cada id para a tela que recarrega.
    Task {
        task: Task,
    },
    /// A tarefa saiu do painel.
    TaskGone {
        id: String,
    },
    /// As configurações do app (`settings.rs`): ao subir e a cada troca. Estado, como a tarefa: não se
    /// grava em `tela.jsonl`, e o app guarda a última para a tela que recarrega.
    Settings {
        settings: Settings,
        /// Presente quando o motor é o `agy`: só com ele há análise, e a aba dela.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[cfg_attr(test, ts(optional))]
        agy: Option<bool>,
    },
    /// As regras de trabalho (`rules.rs`), a lista inteira ao subir e a cada mudança. Estado, como as
    /// configurações: não se grava em `tela.jsonl`, e o app guarda a última.
    Rules {
        rules: Vec<Rule>,
    },
    /// As ordens agendadas e os lembretes ativos (`agenda.rs`), a lista inteira a cada mudança.
    /// Estado, como a tarefa: não se grava em `tela.jsonl`, e o app guarda a última.
    Agenda {
        items: Vec<Scheduled>,
    },
    /// As sessões nas pastas dos repositórios que não foram encerradas (`sessions.rs`), a lista
    /// inteira a cada mudança. Estado, como a agenda.
    Sessions {
        items: Vec<crate::sessions::SessionRow>,
    },
    /// Os PRs parados por causa do operador (`watch::waiting`), a lista inteira a cada mudança; a
    /// conversa mostra uma linha só e o painel a lista. Estado, como a agenda.
    Waiting {
        items: Vec<crate::watch::Waiting>,
    },
    /// O painel dos PRs (`watch::pulls`): os abertos do operador, os que pedem a revisão dele e os que
    /// entraram hoje, a lista inteira a cada olhada no GitHub. `at` é a hora da última que deu certo.
    /// Estado, como a agenda.
    Prs {
        items: Vec<crate::watch::Pull>,
        #[cfg_attr(test, ts(type = "number | null"))]
        at: Option<i64>,
    },
    /// Sem rede: uma mensagem falhou por falta de conexão com o Claude, e nada deu certo depois. Sai a
    /// cada mudança. Estado, como a agenda.
    Offline {
        on: bool,
    },
    /// O primeiro uso: as pastas que o leme achou, para a pessoa marcar o que ele pode ler (`first.rs`). Vazio
    /// quando não é, ou deixou de ser. Estado, como a agenda.
    Welcome {
        first: Option<first::First>,
    },
    /// Uma imagem que a tela pediu (`In::Image`), como endereço `data:`; vazio se não há mais. Não se
    /// grava em `tela.jsonl`: a conversa guarda só o id.
    Image {
        id: String,
        data: String,
    },
    /// `/clear`: a tela esquece o que mostrou. Em `tela.jsonl`, é a marca de onde a conversa
    /// reaberta começa.
    Clear,
    Quit,
    /// A tela de memória (`memory.rs`): o que ela pediu, e de novo depois de cada troca e quando os
    /// selos chegam. Estado: não se grava em `tela.jsonl`.
    Memory {
        memory: Memory,
    },
    /// Resultado de uma transcrição de microfone (`In::Transcribe`): texto redigido ou erro. Não se
    /// grava em `tela.jsonl`.
    Transcript {
        text: String,
        #[serde(default)]
        error: Option<String>,
    },
    /// Estado do motor de voz (`audio.rs`): enviado ao subir e durante/após o download.
    /// Estado: não se grava em `tela.jsonl`.
    VoiceStatus {
        status: crate::audio::VoiceStatus,
        /// Responde a um `In::VoiceCheck`, com o id dele.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[cfg_attr(test, ts(optional))]
        asked: Option<u32>,
    },
}

/// O passo do trabalhador de pesquisa (`aprofundar`) num turno: o modelo, o tempo e o custo dele, se
/// passou do teto, se foi parado e se leu a web.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export, export_to = PROTOCOL))]
pub struct Deep {
    pub model: String,
    pub secs: f64,
    pub cost: f64,
    pub capped: bool,
    pub stopped: bool,
    pub web: bool,
}

impl Deep {
    /// Do registro `fundo` (`research::ask`).
    fn of(step: &Value) -> Deep {
        Deep {
            model: step["model"].as_str().unwrap_or("?").into(),
            secs: step["secs"].as_f64().unwrap_or(0.0),
            cost: step["cost"].as_f64().unwrap_or(0.0),
            capped: step["capped"] == true,
            stopped: step["stopped"] == true,
            web: step["web"] == true,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export, export_to = PROTOCOL))]
#[serde(rename_all = "lowercase")]
pub enum Choice {
    Approve,
    /// Aprova o cartão de liberar uma pasta só para o trabalho dele: o leme a fecha depois
    /// (`trust::close_once`).
    Once,
    Refuse,
    Edit,
    /// Troca o quadro de um card (`text` é o quadro novo).
    Board,
    /// Cancela a ação que roda, até a escrita passar pelo portão.
    Cancel,
    /// Tenta de novo a ação que falhou antes de escrever.
    Retry,
    /// Traz de volta o cartão que o leme tirou ou trocou.
    Restore,
}

/// A tarefa aberta numa conversa própria (`/abrir`): o cartão dela, e a frente para onde se volta.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export, export_to = PROTOCOL))]
pub struct Opened {
    pub id: String,
    pub kind: String,
    pub title: String,
    pub state: String,
    /// A pergunta, ou o pedido do trabalho.
    pub question: String,
    /// O resultado inteiro.
    pub text: String,
    /// A frente da conversa principal, para onde «← conversa principal» e `/frente` voltam; vazia na ficha
    /// (`Out::Side`), que não sai dela.
    pub back: String,
    /// A tarefa que já saiu do painel (terminou há mais de `tasks::SHOWN_MS`): a tela não a tem mais.
    #[serde(default)]
    pub task: Option<Box<tasks::Task>>,
}

impl Opened {
    fn of(s: &tasks::Saved, back: String) -> Opened {
        let t = &s.task;
        let briefing = (s.briefing.as_ref()).and_then(|b| std::fs::read_to_string(b).ok());
        Opened {
            id: t.id.clone(),
            kind: t.kind.clone(),
            title: t.title.clone(),
            state: t.state.clone(),
            question: s.pergunta.clone().or(briefing).unwrap_or_default(),
            // Rodando, ainda não há resultado: o cartão segue o painel.
            text: match t.state.as_str() {
                "rodando" => String::new(),
                _ => (t.text.as_deref().map(research::for_screen))
                    .or(t.summary.clone())
                    .unwrap_or_else(|| "(sem resultado)".into()),
            },
            back,
            task: (t.ended_at)
                .is_some_and(|e| time::now_ms() - e > tasks::SHOWN_MS)
                .then(|| {
                    let mut old = Task {
                        detail: tasks::told_detail(t),
                        text: t.text.as_deref().map(research::for_screen),
                        ..t.clone()
                    };
                    hide_unchecked(&mut old.wanted);
                    Box::new(old)
                }),
        }
    }
}

/// A nota do que não se conferiu fica no registro: na tela ela não vai, e o item não aparece como feito.
fn hide_unchecked(wanted: &mut [tasks::Step]) {
    for item in wanted {
        // A de uma etapa que ficou para depois diz o que ela espera.
        if item.state != "falhou" && item.state != "depois" && item.note.take().is_some() {
            item.state = "depois".into();
        }
    }
}

/// Uma mensagem na fila da frente dela.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export, export_to = PROTOCOL))]
pub struct Queued {
    pub ws: String,
    pub text: String,
    /// O uuid da mensagem (`Mine::id`).
    #[serde(default)]
    pub id: Option<String>,
}

/// Uma frente ligada à atual (`links.toml`): o chip que leva a ela, e o porquê.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export, export_to = PROTOCOL))]
pub struct Linked {
    pub ws: String,
    pub why: String,
}

/// O que a tela manda para o motor.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export, export_to = PROTOCOL))]
#[serde(tag = "t", rename_all = "lowercase")]
pub enum In {
    /// Uma linha, como na REPL: mensagem, comando, ou a decisão do cartão pendente (Enter, `x`, `e`).
    /// Com imagens, é sempre uma mensagem (ou um `/fundo`), nunca a decisão de um cartão.
    Line {
        text: String,
        #[serde(default)]
        #[cfg_attr(test, ts(optional))]
        images: Option<Vec<Pasted>>,
        /// O uuid que a tela deu à linha: o núcleo o devolve em `Out::Got`, e a mesma linha mandada de
        /// novo não vira outro pedido.
        #[serde(default)]
        #[cfg_attr(test, ts(optional))]
        id: Option<String>,
        /// O trabalho ou a pesquisa da ficha (`Open`) a que a linha vai, em qualquer estado, sem trocar a
        /// conversa. É sempre texto para ele: nem comando, nem `@frente`, nem decisão de cartão.
        #[serde(default)]
        #[cfg_attr(test, ts(optional))]
        task: Option<String>,
        /// A linha é o comando que um botão manda por baixo: roda, mas o comando não é fala do operador e
        /// não vai à conversa. Do «A fundo» (`/fundo pergunta`), aparece só a pergunta.
        #[serde(default)]
        #[cfg_attr(test, ts(optional))]
        click: Option<bool>,
    },
    /// Abre ao lado a ficha de um trabalho ou de uma pesquisa (`Out::Side`), sem trocar a conversa; nulo a
    /// fecha. Uma por vez. O núcleo não guarda qual estava aberta: a tela pede de novo ao recarregar.
    Open {
        #[serde(default)]
        id: Option<String>,
    },
    /// O pedido `id` (`Out::Asking`) já não espera nada do operador; com o id de um trabalho que terminou em
    /// parte, ele fica como está.
    Dismiss { id: String },
    /// «Tentar de novo» na mensagem `id` (`Out::Mine`), que não deu certo.
    Again { id: String },
    /// A máquina ficou sem rede, ou ela voltou, como a tela o vê: uma dica para o núcleo conferir na hora.
    Online { on: bool },
    /// Pede uma imagem da conversa pelo id, para mostrar.
    Image { id: String },
    /// A decisão de um cartão pelo id. `edit` com `text` troca o texto; sem, a próxima linha troca.
    Decide {
        #[cfg_attr(test, ts(type = "number"))]
        id: i64,
        choice: Choice,
        #[serde(default)]
        #[cfg_attr(test, ts(optional))]
        text: Option<String>,
        /// O Enter na caixa vazia, com o cartão que a tela escolheu: vale o mesmo intervalo do Enter
        /// logo depois de uma decisão.
        #[serde(default)]
        #[cfg_attr(test, ts(optional))]
        enter: Option<bool>,
    },
    /// O que o operador diz a um trabalho sem abrir a conversa dele: a resposta à pergunta, na conversa ou
    /// na ficha.
    Answer { id: String, text: String },
    /// O botão da próxima etapa de um trabalho: `text` é o que ele mostrava (`Task::next`).
    Next { id: String, text: String },
    /// Edita (com `text`) ou tira (sem) a mensagem `n` que o operador deixou para a tarefa e que ela
    /// ainda não leu (`tasks::retell`).
    Told {
        id: String,
        n: u32,
        #[serde(default)]
        #[cfg_attr(test, ts(optional))]
        text: Option<String>,
    },
    /// O primeiro uso, «Escolher outra». A tela manda sem a pasta; o app abre a escolha de pasta do sistema e
    /// a põe aqui. Ela volta na lista, marcada (`Out::Welcome`).
    Pick {
        #[serde(default)]
        #[cfg_attr(test, ts(optional))]
        folder: Option<String>,
    },
    /// O primeiro uso, «Começar»: grava as pastas marcadas, como vieram na lista. O núcleo sai, e o app o
    /// sobe de novo já com elas.
    Start { folders: Vec<String> },
    /// Troca as configurações do app: o núcleo grava e manda de volta (`Out::Settings`).
    Settings { settings: Settings },
    /// Muda uma regra de trabalho (`rules::apply`): o núcleo grava e manda a lista (`Out::Rules`).
    Rule { change: RuleChange },
    /// Para os turnos em andamento (o mesmo que ligar `STOP`).
    Stop,
    /// Para só a resposta à mensagem `id` (`Out::Answers`): as outras continuam.
    Halt { id: String },
    /// Termina o motor: os cérebros morrem e sai `Out::Quit`.
    Quit,
    /// Abre (ou refaz) a tela de memória: a busca, ou as lembranças de uma resposta (`refs`).
    Memory {
        query: String,
        #[serde(default)]
        #[cfg_attr(test, ts(optional))]
        refs: Option<Vec<Memo>>,
    },
    /// «Não vale mais» numa lembrança, ou, com `back`, a volta dela.
    Invalid {
        memo: Memo,
        #[serde(default)]
        back: bool,
    },
    /// O cartão de uma frente editado na tela; `base` é o cartão que ela abriu.
    Card {
        ws: String,
        text: String,
        base: String,
    },
    /// Áudio gravado no app (WAV PCM 16-bit em base64) para transcrever no núcleo (`Out::Transcript`).
    Transcribe {
        wav_b64: String,
        #[serde(default)]
        #[cfg_attr(test, ts(optional))]
        lang: Option<String>,
    },
    /// A gravação começou (`on`) ou foi cancelada: o motor de transcrição carrega enquanto se fala.
    Listen { on: bool },
    /// Baixa sob demanda o motor neural offline (`sherpa-onnx` + Parakeet), enviando
    /// atualizações de estado em `Out::VoiceStatus`.
    VoiceSetup,
    /// A tela pergunta o estado do motor na hora do clique (`Out::VoiceStatus` com o mesmo id).
    VoiceCheck { id: u32 },
}

pub struct Chat<'a> {
    cfg: &'a Config,
    tx: Screen,
    c: Connection,
    pool: Pool,
    current: Option<(String, i64)>,
    /// A última mensagem mandada e as imagens dela, para o `/mover`.
    last: Option<(String, Vec<String>)>,
    /// A frente, o texto e o id da rodada (depois que o turno a grava) da última mensagem mandada.
    last_round: Option<(String, String, Option<String>)>,
    /// O uuid da última mensagem da conversa principal, para o `/mover`.
    last_id: Option<String>,
    /// A mensagem que `send` vai mandar já está na tela com este uuid: o recibo continua nela.
    resent: Option<String>,
    /// O recibo de cada mensagem, como a tela já o tem.
    fated: HashMap<String, requests::Fate>,
    /// Turnos que o `/mover` tirou da frente errada antes de gravarem a rodada: a frente e o texto.
    unlearn: HashSet<(String, String)>,
    /// Um `@frente` sem texto (ou `/frente`) trocou a frente: (para onde, de onde). A linha da
    /// próxima mensagem para lá oferece voltar.
    came: Option<(String, String)>,
    last_prompt: String,
    spent: f64,
    /// Propostas esperando a decisão, na ordem em que os cartões apareceram. Nenhuma expira: cada uma
    /// espera o operador decidir, com as mensagens que vierem no meio e com o leme fechado e reaberto.
    pending: Vec<i64>,
    /// O que cada cartão mostrou por último (`args_hash`): a aprovação só vale para isso.
    seen: HashMap<i64, String>,
    /// O cartão que as teclas decidem (Enter, `x`, `e`), sem mensagem depois dele. Ele fica com elas até
    /// se decidir: o que chega depois não as toma.
    near: Option<i64>,
    /// Outro cartão apareceu abaixo do das teclas: a próxima tecla só o traz de volta para perto.
    covered: bool,
    /// As linhas valem como teclas de cartão (a TUI). O app decide cada cartão pelo id, com o que ele tem
    /// à vista, e o que vem da caixa dele é sempre mensagem ou comando.
    keys: bool,
    /// As aprovações que deram com o banco ocupado, com o nome digitado e o `args_hash` aprovado: vão de
    /// novo sozinhas, e só para aquilo.
    retry: Vec<Approval>,
    editing: Option<i64>,
    /// Os turnos rodando: o da conversa principal de cada frente, com o nome dela, e os que correm ao lado
    /// (`lane`).
    running: HashMap<String, Running>,
    /// As mensagens que esperam, na ordem em que chegaram: as de um turno que já roda (`Waiting::joins`), que ele lê
    /// na próxima pausa (`brain::Inbox`), e as que começam quando houver lugar (`Chat::room`).
    queue: VecDeque<Waiting>,
    /// Quantas a tela mostra na fila.
    shown: usize,
    /// Os pedidos que esperam o operador, como a tela os tem.
    asks: Vec<Asking>,
    /// O uuid da linha que a tela mandou e o motor trata agora.
    line_id: Option<String>,
    /// Por onde a thread de cada turno devolve o cérebro e o resultado.
    ended: (Sender<Ended>, Receiver<Ended>),
    /// As tarefas em segundo plano que o painel já recebeu, e as que já tiveram o fim gravado.
    tasks: Seen,
    recorded: HashSet<String>,
    /// As análises cuja resposta não saiu porque o Claude falhou: voltam depois do próximo turno que der
    /// certo (`analyses`), e não a cada passada, que gastaria as tentativas em instantes.
    held: Vec<String>,
    /// A conversa de cada trabalho aberto (na principal e na ficha), como a tela já a tem.
    talked: HashMap<String, Vec<tasks::Told>>,
    /// Até onde se leu o transcript dos trabalhos abertos (`agents::listen`).
    ears: agents::Last,
    /// Uma conversa aberta espera resposta: vale olhar o registro dela a cada `LISTEN_EVERY`.
    hearing: bool,
    /// A tarefa aberta numa conversa própria (`/abrir`), e a frente para onde se volta.
    opened: Option<Opened>,
    /// A ficha aberta ao lado (`In::Open`), como a tela já a tem.
    side: Option<(String, Option<Out>)>,
    /// De quem é o que o motor diz agora (`Note::ws`): a tarefa da ficha, ou vazio, a principal.
    about: String,
    /// Quantas propostas aprovadas estão rodando, cada uma na sua thread.
    acting: Arc<AtomicUsize>,
    /// As propostas rodando, cada uma com o `Watch` que cancela até a escrita passar pelo portão.
    acts: Arc<Mutex<HashMap<i64, Arc<worker::Watch>>>>,
    /// As canceladas antes da escrita, que a thread devolve ao motor: voltam a esperar a decisão.
    back: (Sender<i64>, Receiver<i64>),
    /// Quando o operador decidiu, ou um cartão chegou, mudou ou voltou para perto: uma tecla logo depois
    /// não decide nada, porque foi apertada antes de ele ver o que está ali (`early`).
    guard: Option<Instant>,
    /// O aviso de que a tecla não valeu já saiu para o cartão que está perto da caixa: a tecla presa
    /// repete, e o aviso não.
    warned: bool,
    /// O que a tela de memória pediu por último (para mandar de novo depois de uma troca), e a vez
    /// do pedido: a conferência dos selos que acaba depois de outro pedido não manda a lista velha.
    memory: Option<memory::Ask>,
    asked: Arc<AtomicUsize>,
    /// A agenda que o painel já recebeu, a pesquisa de uma ordem rodando (uma por vez, numa thread)
    /// e quando este núcleo subiu: o que venceu antes passou com o leme fechado.
    agenda: Vec<Scheduled>,
    agenda_run: Option<(String, Receiver<agenda::Ran>)>,
    since: i64,
    /// As sessões que o painel já recebeu.
    sessions: Vec<crate::sessions::SessionRow>,
    /// Os PRs que esperam o operador e que a tela já recebeu.
    waiting: Vec<crate::watch::Waiting>,
    pulls: (Vec<crate::watch::Pull>, Option<i64>),
    /// O que a tela do primeiro uso oferece, enquanto ele dura.
    first: Option<first::First>,
    /// Desde quando está sem rede.
    offline: Option<i64>,
    /// Quando se viu pela última vez que não havia rede.
    tried: Instant,
    /// A conferência da rede (`probe`), rodando.
    probe: Option<Probe>,
    /// Nesta queda, uma olhada no GitHub que deu certo já pediu a conferência.
    looked: bool,
    /// As regras de trabalho que a tela já recebeu: a conversa as muda noutro processo (`leme mcp`).
    rules: Vec<Rule>,
    /// O que impede de ler o arquivo das regras, já dito na conversa.
    rules_trouble: Option<String>,
}

/// Com tantas respostas em andamento, a mensagem de uma frente ocupada espera: cada uma é um processo do Claude Code e
/// gasta do limite da conta.
const TOGETHER: usize = 3;

/// A chave do turno que responde a mensagem `n` ao lado da conversa principal da frente `ws`. O nome de uma frente
/// nunca tem `#` (`fronts::slug`).
fn lane(ws: &str, n: i64) -> String {
    format!("{ws}#{n}")
}

/// A frente de um turno, pela chave dele.
pub fn front_of(key: &str) -> &str {
    key.split('#').next().unwrap_or(key)
}

/// Um turno rodando.
struct Running {
    stop: Arc<AtomicBool>,
    /// A frente dele.
    ws: String,
    /// O número da mensagem que o abriu, e o uuid dela na tela.
    n: i64,
    id: Option<String>,
    /// Quando começou, e a última proposta de antes dele.
    now: i64,
    before: i64,
    /// A conversa principal, se ela já existia: dela parte a cópia que responde ao lado, já com estas regras de
    /// trabalho.
    root: Option<String>,
    rules: String,
    /// Por onde entra o que o operador diz no meio, e por onde ele diz que está mudo.
    inbox: Arc<Mutex<brain::Inbox>>,
    /// A mensagem dele já parou uma vez no meio.
    again: bool,
    /// Abriu sem vaga, só para dizer de quem a mensagem é (`Chat::sorts`).
    sorting: bool,
    /// O silêncio que já pediu a conferência da rede, e quando.
    asked: Option<(Instant, Instant)>,
}

impl Running {
    /// Desde quando ele não ouve nada do Claude, se já passou de `brain::QUIET`.
    fn silent(&self) -> Option<Instant> {
        let since = self.inbox.lock().unwrap().silent;
        since.filter(|t| t.elapsed() >= brain::QUIET)
    }
}

/// Uma conferência da rede rodando. Largada, o processo dela morre junto: sem rede, o Claude Code insiste por uns 3
/// min, também com o leme fechado.
struct Probe {
    up: Receiver<bool>,
    /// Quem a pediu foi um turno mudo, e não a tela ou a fila.
    silence: bool,
    watch: Arc<worker::Watch>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Drop for Probe {
    fn drop(&mut self) {
        self.watch.cancel();
        let _ = self.thread.take().map(std::thread::JoinHandle::join);
    }
}

/// Uma mensagem já roteada, que começa agora ou espera a frente.
struct Waiting {
    /// O número e o uuid dela (`requests`).
    n: i64,
    id: String,
    route: Route,
    body: String,
    /// As imagens da mensagem, pelo id (`images.rs`).
    images: Vec<String>,
    /// Vai com a ordem de aprofundar (`/fundo`).
    deep: bool,
    /// Veio de `/mover` ou do marcador de rota: não se reenvia de novo.
    moved: bool,
    /// O turno dela parou no meio, por falta de rede ou porque o leme fechou, e vai de novo sozinha: o que ele
    /// escreveu dá lugar à resposta nova.
    again: bool,
    /// A conversa trocou de frente com esta mensagem: a frente de onde ela veio.
    from: Option<String>,
    /// O pedido volta porque a análise dele acabou.
    back: Option<Back>,
    /// Ela é do que outro turno já responde: o número do pedido. Espera por ele enquanto ele roda. `0`: uma cópia já
    /// disse que é outro assunto, e ela só espera a vaga (`Chat::sorts`).
    joins: Option<i64>,
}

impl Waiting {
    /// A mensagem que ficou gravada e vai de novo.
    fn kept(r: requests::Request, again: bool) -> Waiting {
        Waiting {
            n: r.n,
            id: r.id,
            route: Route {
                ws: r.ws,
                why: Why::Sticky,
            },
            body: r.text,
            images: r.images,
            deep: r.deep,
            moved: false,
            again,
            from: None,
            back: None,
            joins: None,
        }
    }
}

/// O que uma análise trouxe para o pedido dela (`sessions::ended`).
struct Back {
    /// A tarefa dela.
    task: String,
    text: String,
    /// O passo dela, com o custo; nulo se ela não respondeu.
    step: Value,
    /// A palavra do operador no turno (`come_back`).
    said: Option<String>,
}

/// Um turno que terminou na thread dele: o cérebro volta ao pool e o resto acontece no motor
/// (`finish`).
struct Ended {
    n: i64,
    /// Os pedidos de antes, sem destino, que ele cobrou.
    charged: Vec<i64>,
    /// `None`: ele não subiu, e o turno nem começou.
    brain: Option<Brain>,
    out: Result<TurnOut, String>,
    /// O turno como fechou: `contaminado` e os `passos` dos trabalhadores.
    turn: Value,
    ws: String,
    /// A chave dele em `Chat::running`: a frente, ou a do turno ao lado (`lane`).
    key: String,
    /// A conversa em que ele abriu: as propostas dele a levam.
    session: String,
    body: String,
    images: Vec<String>,
    prompt: String,
    model: String,
    deep: bool,
    moved: bool,
    now: i64,
    /// A última proposta antes do turno: as novas da frente viram cartões.
    before: i64,
    /// O turno anterior da frente pensou a fundo: o modelo da frente escreve no cache dele o que o
    /// modelo forte disse, e isso não é cache quebrado.
    after_thought: bool,
    /// Foi o turno que responde com o que uma análise trouxe: a tarefa dela.
    back: Option<String>,
}

/// Uma aprovação que espera o banco: o nome digitado (T3) e o `args_hash` do que o operador aprovou.
#[derive(Clone)]
struct Approval {
    id: i64,
    typed: Option<String>,
    seen: Option<String>,
}

/// A pausa antes de repetir na mesma sessão um turno que falhou sem rodar nada.
const RETRY_PAUSE: Duration = Duration::from_secs(if cfg!(test) { 0 } else { 3 });

/// A falha do Claude Code em português comum; o que não se conhece vai como veio.
fn plain_error(e: &str) -> String {
    let lower = e.to_lowercase();
    let has = |words: &[&str]| words.iter().any(|w| lower.contains(w));
    let said = if has(&["overloaded", "529"]) {
        "o serviço do Claude está sobrecarregado agora"
    } else if has(&["usage limit", "rate limit", "rate_limit", "429"])
        || crate::worker::account_limit(e)
    {
        "o limite de uso da conta foi atingido por agora"
    } else if brain::no_network(e) {
        "não consegui falar com o Claude: confira a internet"
    } else if has(&["authentication", "401", "please run /login"]) {
        "a conta do Claude não está conectada: abra o `claude` e entre de novo"
    } else {
        return e.to_string();
    };
    format!("{said}. A conversa está guardada: mande a mensagem de novo daqui a pouco.")
}

/// O motor numa thread: cada entrada vira um `input`, uma por vez, e o turno de cada mensagem roda
/// numa thread dele, então o motor nunca fica preso num turno: a próxima mensagem chega com o turno
/// rodando, vai direto se for para outra frente e espera na fila se for para a mesma. Parado, mostra
/// os eventos novos e aposenta os cérebros quietos. Acaba com `In::Quit`, `/sair` ou quando a tela
/// fecha o canal, depois de os turnos rodando terminarem (com `STOP`, parados).
///
/// `keys`: as linhas também são as teclas de um cartão (a TUI).
pub fn core(cfg: &Config, rx: Receiver<In>, tx: Sender<Out>, keys: bool) -> Res<()> {
    cfg.ensure_data_dir()?;
    crate::audio::remove_old_voice(cfg);
    let mut chat = Chat::new(cfg, db::open(&cfg.db_path())?, tx);
    chat.keys = keys;
    // As configurações primeiro (o tema e o modo de leitura valem para o que vem). A conversa de antes
    // volta à tela, e a linha de abertura vem depois dela; nenhuma das duas se grava de novo (a
    // abertura viria repetida a cada vez que o leme abre). O que vem depois da abertura é novo.
    chat.tx.show(Out::Settings {
        settings: settings::load(&cfg.conf_dir),
        agy: (cfg.backend == crate::config::Backend::Agy).then_some(true),
    });
    chat.rules_panel();
    if !keys && let Some(first) = first::welcome(cfg, &chat.c)? {
        chat.first = Some(first.clone());
        chat.tx.show(Out::Welcome { first: Some(first) });
    }
    chat.tx.show(Out::VoiceStatus {
        status: crate::audio::status(cfg),
        asked: None,
    });
    // Os cartões que ainda esperam vêm no fim, como estão no banco: é o que o operador tem a decidir.
    let waiting = actions::waiting(&chat.c)?;
    let mut back = HashSet::new();
    for o in saved(&cfg.data_dir.join(SCREEN), KEEP) {
        match &o {
            Out::Mine { id: Some(id), .. } => {
                back.insert(id.clone());
            }
            Out::Fate { id, fate, note, to } => {
                let f = requests::Fate {
                    id: id.clone(),
                    fate: fate.clone(),
                    note: note.clone(),
                    to: to.clone(),
                };
                chat.fated.insert(id.clone(), f);
            }
            _ => {}
        }
        match &o {
            Out::Proposal { id, .. }
            | Out::Running { id, .. }
            | Out::Decided { id, .. }
            | Out::Checked { id, .. }
                if waiting.contains(id) => {}
            _ => {
                chat.tx.show(o);
            }
        }
    }
    for id in waiting {
        chat.pending.push(id);
        let card = chat.card(id)?;
        chat.tx.show(card);
    }
    let fronts = fronts::sync(&chat.c, cfg)?;
    chat.tx.show(Out::Note {
        level: Level::Rule,
        text: format!(
            "leme · {} · /ajuda",
            fronts::index_line(&fronts, time::now_ms())
        ),
        ws: String::new(),
    });
    // Os recibos de antes já estão na conversa guardada: daqui em diante vai só o que mudar, e o que mudou no
    // último segundo antes de fechar (`fates`). O de uma mensagem que não voltou à tela não vai.
    for f in requests::fates(&chat.c)? {
        if !back.contains(&f.id) {
            chat.fated.insert(f.id.clone(), f);
        }
    }
    // Os pedidos que o leme não terminou antes de fechar voltam à fila, na ordem.
    if let Err(e) = chat.pick_up(true) {
        chat.note(Level::Warn, format!("erro nos pedidos: {e}"));
    }
    let rules = chat.rules_trouble.as_deref().map(rules_unread);
    for text in old_keys(cfg).into_iter().chain(rules) {
        chat.tx.show(Out::Note {
            level: Level::Warn,
            text,
            ws: String::new(),
        });
    }
    // O que passou com o leme fechado vem logo abaixo da abertura, antes de qualquer mensagem.
    if let Err(e) = chat.agenda() {
        chat.note(Level::Warn, format!("erro na agenda: {e}"));
    }
    let mut seen: i64 = chat
        .c
        .query_row("SELECT coalesce(max(id), 0) FROM event", [], |r| r.get(0))?;
    let (mut retired, mut looked) = (Instant::now(), Instant::now());
    let mut listened = Instant::now();
    let mut quitting = false;
    // Os trabalhos que o leme começou: o estado deles pelo CLI, numa thread ao lado do motor (o fim
    // chama um modelo para o resumo e não pode prender a conversa), no app e na TUI.
    let quit = AtomicBool::new(false);
    std::thread::scope(|scope| {
        scope.spawn(|| agents::watch(cfg, &quit));
        scope.spawn(|| release::watch(cfg, &quit));
        loop {
            while let Ok(e) = chat.ended.1.try_recv() {
                if let Err(e) = chat.finish(e) {
                    chat.note(Level::Warn, format!("erro: {e}"));
                }
            }
            chat.reopen();
            chat.mind();
            // O turno leu uma das que esperavam: a fila da tela encolhe.
            if chat.queue.iter().filter(|w| chat.in_line(w)).count() != chat.shown {
                chat.queued();
            }
            // A tela liga o `STOP` direto (o Ctrl+C da TUI, o botão do app).
            if STOP.swap(false, Ordering::SeqCst) {
                chat.stop();
            }
            if quitting {
                // Sair espera também o envio aprovado que está no meio: cortá-lo deixaria a proposta
                // sem o resultado gravado. A pesquisa de uma ordem recebe o pedido de parar e grava o
                // que tinha.
                if let Some((id, _)) = &chat.agenda_run {
                    agenda::stop(cfg, id);
                    let _ = chat.agenda_done();
                }
                if chat.running.is_empty()
                    && chat.acting.load(Ordering::SeqCst) == 0
                    && chat.agenda_run.is_none()
                {
                    break;
                }
                std::thread::sleep(TICK);
                continue;
            }
            match rx.recv_timeout(TICK) {
                Ok(In::Stop) => chat.stop(),
                Ok(In::Quit) | Err(RecvTimeoutError::Disconnected) => quitting = true,
                Ok(input) => match chat.input(input) {
                    Ok(true) => quitting = true,
                    Ok(false) => {}
                    Err(e) => chat.note(Level::Warn, format!("erro: {e}")),
                },
                Err(RecvTimeoutError::Timeout) => {
                    if chat.hearing && listened.elapsed() >= LISTEN_EVERY {
                        listened = Instant::now();
                        chat.talk();
                    }
                    if looked.elapsed() >= EVENTS_EVERY {
                        looked = Instant::now();
                        if let Err(e) = chat.retry() {
                            chat.note(Level::Warn, format!("erro: {e}"));
                        }
                        if let Err(e) = chat.late() {
                            chat.note(Level::Warn, format!("erro: {e}"));
                        }
                        chat.drain();
                        if let Err(e) = chat.pick_up(false) {
                            chat.note(Level::Warn, format!("erro nos pedidos: {e}"));
                        }
                        if let Err(e) = chat.tasks() {
                            chat.note(Level::Warn, format!("erro nas tarefas: {e}"));
                        }
                        if let Err(e) = chat.agenda() {
                            chat.note(Level::Warn, format!("erro na agenda: {e}"));
                        }
                        if let Err(e) = chat.fates() {
                            chat.note(Level::Warn, format!("erro nos recibos: {e}"));
                        }
                        if let Err(e) = chat.sessions_panel() {
                            chat.note(Level::Warn, format!("erro nas análises: {e}"));
                        }
                        chat.rules_panel();
                        if let Err(e) = chat.waiting_panel() {
                            chat.note(Level::Warn, format!("erro nos PRs: {e}"));
                        }
                        if let Err(e) = chat.new_events(&mut seen) {
                            chat.note(Level::Warn, format!("erro nos eventos: {e}"));
                        }
                    }
                    if retired.elapsed() > Duration::from_secs(60) {
                        retired = Instant::now();
                        chat.pool.retire_idle(time::now_ms());
                    }
                }
            }
        }
        quit.store(true, Ordering::SeqCst);
    });
    chat.pool.shutdown();
    // O download de voz pedido na tela não continua sozinho depois de o leme fechar.
    crate::audio::stop_downloads();
    // Nem a conferência da rede: depois do `Quit`, o processo pode acabar a qualquer hora.
    chat.probe = None;
    chat.out(Out::Quit);
    Ok(())
}

/// Quanto esperar entre uma conferência da rede e outra, sem ela há `off` ms: cada uma sobe um processo, então
/// a espera cresce com o tempo, de 20 s a 5 min. `rare`: 5 min desde o começo.
fn probe_every(off: i64, rare: bool) -> Duration {
    let most = OFFLINE_EVERY * 15;
    match rare {
        true => most,
        false => Duration::from_millis(off.max(0) as u64 / 10).clamp(OFFLINE_EVERY, most),
    }
}

/// Quem responde com a análise é este leme, e não outro que está aberto.
fn ours(s: &tasks::Saved) -> bool {
    let me = std::process::id();
    s.nucleo.is_none_or(|p| p == me || !tasks::alive(p, "leme"))
}

/// O que está na hora de fazer: olhar o GitHub e a passada inteira, com o ingest. `last` e `looked`: há
/// quanto tempo foi a última passada inteira e a última olhada.
fn due(last: Option<Duration>, looked: Option<Duration>, offline: bool) -> (bool, bool) {
    let whole = last.is_none_or(|t| t >= WATCH_EVERY);
    let back = offline && looked.is_none_or(|t| t >= OFFLINE_EVERY);
    (whole || back, whole)
}

/// A cada 5 min, ao lado da conversa: o vigia do gh (os merges e o que mudou nos PRs abertos viram
/// eventos; na abertura do dia, o resumo) e o ingest (a memória acompanha as outras sessões). A
/// primeira passada roda ao abrir, o vigia antes, para o resumo chegar logo; para quando `quit` liga.
/// Sem rede, só o vigia, a cada 20 s. No primeiro uso, espera a escolha das pastas.
pub fn watcher(cfg: &Config, quit: &AtomicBool) {
    if let Err(e) = first::wait(cfg, quit) {
        eprintln!("leme: não conferi o primeiro uso: {e}");
    }
    let mut last: Option<Instant> = None;
    let mut looked: Option<Instant> = None;
    while !quit.load(Ordering::SeqCst) {
        let since = |t: Option<Instant>| t.map(|t| t.elapsed());
        let (look, whole) = due(since(last), since(looked), OFFLINE.load(Ordering::SeqCst));
        if look {
            looked = Some(Instant::now());
            let _ = watch::pass(cfg, |a| check::run("gh", a));
        }
        if whole {
            last = looked;
            if cfg.ingest_live() {
                let _ = ingest::ingest(cfg);
            }
        }
        std::thread::sleep(Duration::from_millis(200));
    }
}

impl<'a> Chat<'a> {
    pub fn new(cfg: &'a Config, c: Connection, tx: Sender<Out>) -> Chat<'a> {
        Chat {
            cfg,
            tx: Screen::open(&cfg.data_dir.join(SCREEN), tx),
            c,
            pool: Pool::default(),
            current: None,
            last: None,
            last_round: None,
            last_id: None,
            resent: None,
            fated: HashMap::new(),
            unlearn: HashSet::new(),
            came: None,
            last_prompt: String::new(),
            spent: 0.0,
            pending: Vec::new(),
            seen: HashMap::new(),
            near: None,
            covered: false,
            keys: true,
            retry: Vec::new(),
            editing: None,
            running: HashMap::new(),
            queue: VecDeque::new(),
            shown: 0,
            asks: vec![],
            line_id: None,
            ended: std::sync::mpsc::channel(),
            tasks: Seen::default(),
            recorded: HashSet::new(),
            held: Vec::new(),
            talked: HashMap::new(),
            ears: agents::Last::default(),
            hearing: false,
            side: None,
            about: String::new(),
            opened: None,
            acting: Arc::default(),
            acts: Arc::default(),
            back: std::sync::mpsc::channel(),
            guard: None,
            warned: false,
            memory: None,
            asked: Arc::default(),
            agenda: Vec::new(),
            agenda_run: None,
            since: time::now_ms(),
            sessions: Vec::new(),
            waiting: Vec::new(),
            pulls: (Vec::new(), None),
            offline: None,
            tried: Instant::now(),
            probe: None,
            looked: false,
            first: None,
            rules: Vec::new(),
            rules_trouble: crate::rules::trouble(cfg),
        }
    }

    /// Devolve `true` para sair.
    pub fn input(&mut self, input: In) -> Res<bool> {
        match input {
            In::Line {
                text,
                images,
                id,
                task,
                click,
            } => {
                let id = id.filter(|id| brain::is_uuid(id));
                // Quem já conversa não está mais no primeiro uso.
                if self.first.take().is_some() {
                    self.out(Out::Welcome { first: None });
                }
                // Mandada de novo depois de uma queda do núcleo: já está gravada.
                if let Some(id) = &id
                    && requests::number(&self.c, id)?.is_some()
                {
                    self.out(Out::Got { id: id.clone() });
                    return Ok(false);
                }
                self.line_id = Some(id.clone().map_or_else(brain::uuid, Ok)?);
                let pics = images.as_ref().is_some_and(|p| !p.is_empty());
                let done = match images {
                    _ if task.is_some() => {
                        let task = task.unwrap_or_default();
                        self.about(&task, |c| {
                            if let Err(e) = c.aside(&task, text.trim(), pics) {
                                c.note(Level::Warn, e.to_string());
                            }
                        });
                        Ok(false)
                    }
                    Some(pics) if !pics.is_empty() => self
                        .pictures(text.trim_end(), &pics, click == Some(true))
                        .map(|()| false),
                    _ if click == Some(true) && text.starts_with('/') => {
                        self.press(text.trim_end())
                    }
                    _ => self.handle(text.trim_end()),
                };
                self.line_id = None;
                if let Some(id) = id {
                    self.out(Out::Got { id });
                }
                done
            }
            In::Open { id } => {
                if let Some(id) = &id {
                    self.talked.remove(id);
                }
                self.side = id.map(|id| (id, None));
                self.beside();
                self.talk();
                Ok(false)
            }
            // O id de uma tarefa leva `:`, que o de um pedido nunca tem.
            In::Dismiss { id } if id.contains(':') => {
                if let Err(e) = tasks::leave(self.cfg, &id) {
                    self.note(Level::Warn, e.to_string());
                }
                self.tasks()?;
                Ok(false)
            }
            In::Dismiss { id } => {
                requests::dismiss(&self.c, &id)?;
                self.asking()?;
                Ok(false)
            }
            // Só uma dica: o sistema erra para os dois lados (uma VPN, um Wi-Fi sem internet). Quem diz é a
            // conferência, e a que já rodava começou antes disto.
            In::Online { on } => {
                if on == self.offline.is_some() {
                    self.probe = None;
                    self.probe();
                }
                Ok(false)
            }
            In::Again { id } => {
                self.again(&id)?;
                Ok(false)
            }
            In::Image { id } => {
                let data = images::data_url(self.cfg, &id).unwrap_or_default();
                self.out(Out::Image { id, data });
                Ok(false)
            }
            In::Decide {
                id,
                choice,
                text,
                enter,
            } => {
                if enter == Some(true) && self.early() {
                    // A tela já pode ter marcado o cartão como decidido: ele volta, esperando.
                    if self.pending.contains(&id) {
                        self.show(id)?;
                    }
                    return Ok(false);
                }
                self.decide(id, choice, text)?;
                Ok(false)
            }
            In::Answer { id, text } => {
                self.say_to(&id, &text)?;
                Ok(false)
            }
            In::Next { id, text } => {
                // Abrir um trabalho demora: fora daqui, como o de um cartão.
                let (cfg, tx, acting) = (self.cfg.clone(), self.tx.clone(), self.acting.clone());
                let ws = self.about.clone();
                acting.fetch_add(1, Ordering::SeqCst);
                std::thread::spawn(move || {
                    if let Err(e) = agents::start_stage(&cfg, &id, &text) {
                        tx.send(Out::Note {
                            ws,
                            level: Level::Warn,
                            text: db::say(&e.to_string()),
                        });
                    }
                    acting.fetch_sub(1, Ordering::SeqCst);
                });
                Ok(false)
            }
            In::Told { id, n, text } => {
                match tasks::retell(self.cfg, &id, n, text.as_deref()) {
                    // Na conversa do trabalho, a própria mensagem já mostra a mudança.
                    Ok(_) if id.starts_with("trabalho:") => {}
                    Ok(line) => self.note(Level::Dim, line),
                    Err(e) => self.note(Level::Warn, e.to_string()),
                }
                self.tasks()?;
                Ok(false)
            }
            In::Pick { folder } => {
                if let (Some(first), Some(f)) = (&mut self.first, folder) {
                    match first::pick(first, &f) {
                        Ok(()) => {
                            let first = self.first.clone();
                            self.out(Out::Welcome { first });
                        }
                        Err(e) => self.note(Level::Warn, e.to_string()),
                    }
                }
                Ok(false)
            }
            In::Start { folders } => {
                let Some(first) = &self.first else {
                    return Ok(false);
                };
                match first::home().and_then(|h| first::start(self.cfg, &h, first, &folders)) {
                    Ok(()) => Ok(true),
                    Err(e) => {
                        // A oferta continua de pé: a tela não conta com as pastas que ela pediu.
                        let first = self.first.clone();
                        self.out(Out::Welcome { first });
                        self.note(Level::Warn, e.to_string());
                        Ok(false)
                    }
                }
            }
            In::Settings { settings } => {
                let settings = settings::save(&self.cfg.conf_dir, settings)?;
                let agy = (self.cfg.backend == crate::config::Backend::Agy).then_some(true);
                self.out(Out::Settings { settings, agy });
                Ok(false)
            }
            In::Rule { change } => {
                if let Err(e) = crate::rules::apply(self.cfg, &change) {
                    self.note(Level::Warn, e.to_string());
                    // A tela volta a mostrar o que vale.
                    self.rules.clear();
                }
                self.rules_panel();
                Ok(false)
            }
            In::Memory { query, refs } => {
                self.memory = Some(memory::Ask { query, refs });
                self.show_memory(None)?;
                Ok(false)
            }
            In::Invalid { memo, back } => {
                memory::invalid(&self.c, self.cfg, &memo, back)?;
                self.show_memory(None)?;
                Ok(false)
            }
            In::Card { ws, text, base } => {
                let note = memory::save_card(&self.c, self.cfg, &ws, &text, &base)?;
                self.show_memory(note)?;
                Ok(false)
            }
            In::Listen { on } => {
                crate::audio::warm(self.cfg, on);
                Ok(false)
            }
            In::Transcribe { wav_b64, lang } => {
                // Sem os nomes, transcreve do mesmo jeito.
                let names = crate::audio::spoken_names(db::names(&self.c).unwrap_or_default());
                let cfg = self.cfg.clone();
                let tx = self.tx.tx.clone();
                std::thread::spawn(move || {
                    let (text, error) =
                        crate::audio::transcribe(&cfg, &wav_b64, lang.as_deref(), &names);
                    let _ = tx.send(Out::Transcript { text, error });
                });
                Ok(false)
            }
            In::VoiceSetup => {
                let cfg = self.cfg.clone();
                let tx = self.tx.tx.clone();
                std::thread::spawn(move || {
                    crate::audio::download_models(&cfg, |status| {
                        let asked = None;
                        let _ = tx.send(Out::VoiceStatus { status, asked });
                    });
                });
                Ok(false)
            }
            In::VoiceCheck { id } => {
                self.tx.show(Out::VoiceStatus {
                    status: crate::audio::status(self.cfg),
                    asked: Some(id),
                });
                Ok(false)
            }
            In::Halt { id } => {
                self.halt(&id)?;
                Ok(false)
            }
            In::Stop | In::Quit => Ok(false), // o `core` trata antes
        }
    }

    /// Uma mensagem com imagens: grava cada uma e manda o texto com os ids, como qualquer mensagem.
    /// Dos comandos, só o `/fundo` leva imagem. Só com imagem, sem texto, a mensagem vai à frente em
    /// que o operador está (`send`).
    fn pictures(&mut self, line: &str, pics: &[Pasted], click: bool) -> Res<()> {
        let (text, deep) = match line.strip_prefix("/fundo") {
            Some(rest) if rest.is_empty() || rest.starts_with(' ') => (rest.trim(), true),
            _ if line.starts_with('/') => {
                self.note(Level::Warn, "só uma mensagem ou o /fundo levam imagem");
                return Ok(());
            }
            _ => (line, false),
        };
        if self.editing.is_some() {
            self.note(
                Level::Warn,
                "o cartão espera o texto novo: a imagem não entra nele",
            );
            return Ok(());
        }
        let ids = match images::save(self.cfg, pics, time::now_ms()) {
            Ok(ids) => ids,
            Err(e) => {
                self.note(Level::Warn, format!("a mensagem não foi: {e}"));
                return Ok(());
            }
        };
        self.out(Out::Mine {
            text: if click { text } else { line }.into(),
            id: self.line_id.clone(),
            images: ids.clone(),
            ws: String::new(),
        });
        self.near = None;
        self.send(text, None, deep, ids)
    }

    /// O comando que um botão mandou: sem bolha e sem passar pelas teclas do cartão. O `/fundo` é a
    /// exceção, porque a pergunta é dele.
    fn press(&mut self, line: &str) -> Res<bool> {
        if let Some(asked) = line.strip_prefix("/fundo ") {
            self.out(Out::Mine {
                text: asked.trim().into(),
                id: self.line_id.clone(),
                images: vec![],
                ws: String::new(),
            });
        }
        self.said(line)
    }

    /// Uma linha, como a REPL a recebe. Devolve `true` para sair.
    pub fn handle(&mut self, line: &str) -> Res<bool> {
        let job = self.job_of(line);
        if !line.is_empty() && job.is_none() {
            self.out(Out::Mine {
                text: line.into(),
                id: self.line_id.clone(),
                images: vec![],
                ws: String::new(),
            });
        }
        if let Some(id) = self.editing.take() {
            match line {
                "" => self.note(Level::Dim, "texto vazio: ficou o anterior"),
                text => actions::edit_text(&self.c, self.cfg, id, text)?,
            }
            self.show(id)?;
            return Ok(false);
        }
        if !self.keys {
            return self.said(line);
        }
        let key = matches!(line, "" | "x" | "e");
        if key && (line.is_empty() || !self.pending.is_empty()) && self.early() {
            if !self.pending.is_empty() && !std::mem::replace(&mut self.warned, true) {
                self.note(
                    Level::Dim,
                    "o cartão acabou de aparecer: leia e tecle de novo",
                );
            }
            return Ok(false);
        }
        let near = self.near.filter(|id| self.pending.contains(id));
        if let Some(id) = near.filter(|_| !self.covered) {
            match line {
                "" => return self.decide(id, Choice::Approve, None).map(|_| false),
                "x" => return self.decide(id, Choice::Refuse, None).map(|_| false),
                "e" => return self.decide(id, Choice::Edit, None).map(|_| false),
                // `q <quadro>` troca o quadro de um card, e `v <número>`, o da versão.
                typed
                    if let Some(s) = actions::swap(&actions::get(&self.c, id)?)
                        && let Some(to) = typed.strip_prefix(&format!("{} ", s.key)) =>
                {
                    let to = to.trim().to_string();
                    return self.decide(id, Choice::Board, Some(to)).map(|_| false);
                }
                // T3: o nome do alvo digitado é o Enter dele.
                typed if actions::confirm(&actions::get(&self.c, id)?) == Some(typed.trim()) => {
                    // A espera vale para o nome também: o cartão que trocou este tem o mesmo nome de alvo.
                    if self.early() {
                        self.note(
                            Level::Dim,
                            "o cartão acabou de aparecer: leia e tecle de novo",
                        );
                        return Ok(false);
                    }
                    return self
                        .decide(id, Choice::Approve, Some(typed.into()))
                        .map(|_| false);
                }
                _ => {}
            }
        } else if let Some(id) = near.or(self.pending.last().copied())
            && key
        {
            // Com mensagens ou outro cartão no meio, o operador pode nem estar vendo este: ele volta para
            // perto.
            self.near = None;
            self.show(id)?;
            self.note(
                Level::Dim,
                "este cartão ainda espera a sua decisão: tecle de novo para decidir",
            );
            return Ok(false);
        }
        self.said(line)
    }

    /// Na conversa de um trabalho, o que não é comando nem `@frente` é para ele, sem cérebro.
    fn job_of(&self, line: &str) -> Option<String> {
        let o = self.opened.as_ref().filter(|o| o.kind == "trabalho")?;
        let his = self.editing.is_none()
            && !line.is_empty()
            && !line.starts_with('/')
            && !line.trim_start().starts_with('@');
        his.then(|| o.id.clone())
    }

    /// Uma mensagem ou um comando; as teclas do cartão que espera vêm antes (`handle`).
    fn said(&mut self, line: &str) -> Res<bool> {
        if line.is_empty() {
            return Ok(false);
        }
        self.near = None;
        if let Some(id) = self.job_of(line) {
            self.say_to(&id, line)?;
            return Ok(false);
        }
        if !line.starts_with('/') {
            self.send(line, None, false, vec![])?;
            return Ok(false);
        }
        let (cmd, arg) = line
            .split_once(' ')
            .map_or((line, ""), |(a, b)| (a, b.trim()));
        let now = time::now_ms();
        match cmd {
            "/sair" => return Ok(true),
            // Só a tela: o log, o banco e as sessões dos cérebros ficam como estão.
            // O que ainda espera uma decisão volta logo abaixo: limpar a tela não é decidir.
            "/clear" => {
                self.out(Out::Clear);
                self.seen.clear();
                // E o que ainda vai ser respondido, também por uma análise que roda: sem a pergunta, a resposta
                // cairia embaixo de outra.
                let mut open: Vec<i64> = (self.running.values().map(|r| r.n))
                    .chain(self.queue.iter().map(|w| w.n))
                    .collect();
                for s in tasks::all(self.cfg) {
                    if let Some(id) = &s.task.from
                        && (s.espera.is_some() || s.task.depois.is_some())
                        && ours(&s)
                    {
                        open.extend(requests::number(&self.c, id)?);
                    }
                }
                let mut back = Vec::new();
                for m in requests::these(&self.c, &open)? {
                    // A que o `/mover` mandou de novo é a mesma na tela.
                    let id = requests::origin(&self.c, m.n)?;
                    if !self.is_side(&m.ws) && !back.contains(&id) {
                        back.push(id.clone());
                        self.out(Out::Mine {
                            id: Some(id),
                            text: m.text,
                            images: m.images,
                            ws: String::new(),
                        });
                    }
                }
                for id in self.pending.clone() {
                    self.show(id)?;
                }
            }
            "/frente" if arg.is_empty() && self.opened.is_some() => self.close_task(),
            "/abrir" => self.open_task(arg)?,
            "/frente" if arg.is_empty() => {
                for f in fronts::sync(&self.c, self.cfg)? {
                    let here = self.current.as_ref().is_some_and(|(w, _)| *w == f.id);
                    let mark = if here { "▸" } else { " " };
                    self.note(
                        Level::Text,
                        format!(
                            "{mark} {} · {} · {}",
                            f.id,
                            f.state.as_str(),
                            fronts::ago(now - f.last_active)
                        ),
                    );
                }
            }
            "/frente" => {
                let (path, created) = fronts::create(self.cfg, arg)?;
                if created {
                    self.note(Level::Dim, format!("cartão novo: {}", path.display()));
                }
                self.opened = None;
                self.came = self
                    .here(now)
                    .filter(|h| *h != slug(arg))
                    .map(|h| (slug(arg), h));
                self.current = Some((slug(arg), now));
                self.note(Level::Dim, format!("→ {} · escolhida", slug(arg)));
                self.front(&slug(arg));
            }
            "/mover" => match (self.last.clone(), arg.is_empty()) {
                (_, true) => self.note(Level::Text, "diga a frente: /mover <frente>"),
                (None, _) => self.note(Level::Text, "nada para mover ainda"),
                (Some((msg, pics)), _) => {
                    let ws = slug(arg);
                    if !fronts::sync(&self.c, self.cfg)?.iter().any(|f| f.id == ws) {
                        self.note(
                            Level::Text,
                            format!("não há a frente «{ws}»; /frente {ws} cria"),
                        );
                    } else if !self.move_queued(&ws)? {
                        if let Err(e) = self.unlearn_last(&ws) {
                            self.note(
                                Level::Warn,
                                format!("não consegui tirar a resposta da frente errada: {e}"),
                            );
                        }
                        let route = Route {
                            ws,
                            why: Why::Moved,
                        };
                        let id = self.last_id.clone();
                        self.resend(id, &msg, route, false, pics)?;
                    }
                }
            },
            "/por-que" if self.last_prompt.is_empty() => {
                self.note(Level::Text, "nada enviado ainda")
            }
            "/por-que" => {
                let tokens = self.last_prompt.chars().count() / 4;
                self.note(
                    Level::Dim,
                    format!("o que foi junto com a última mensagem (≈{tokens} tokens):"),
                );
                for l in self.last_prompt.clone().lines() {
                    self.note(Level::Text, l);
                }
            }
            "/fundo" if arg.is_empty() => {
                self.note(Level::Text, "diga a pergunta: /fundo <pergunta>")
            }
            "/fundo" => self.send(arg, None, true, vec![])?,
            "/cancelar-acao" => {
                let mut ids: Vec<i64> = self.acts.lock().unwrap().keys().copied().collect();
                ids.sort_unstable();
                match ids.last().and_then(|&id| self.cancel(id)) {
                    Some(true) => self.note(Level::Dim, "cancelando…"),
                    Some(false) => {}
                    None => self.note(Level::Dim, "nada rodando que dê para cancelar"),
                }
            }
            "/parar" if arg.is_empty() => self.stop(),
            // Uma tarefa só: o botão «parar» do painel, ou digitado.
            "/parar" => match tasks::stop(self.cfg, arg) {
                Ok(line) => self.note(Level::Dim, line),
                Err(e) => self.note(Level::Warn, e.to_string()),
            },
            "/tarefas" => {
                for (i, l) in tasks::lines(self.cfg, arg, now).into_iter().enumerate() {
                    self.note(if i == 0 { Level::Dim } else { Level::Text }, l);
                }
            }
            "/agenda" => {
                for (i, l) in agenda::lines(self.cfg, now).into_iter().enumerate() {
                    self.note(if i == 0 { Level::Dim } else { Level::Text }, l);
                }
            }
            // Os botões «retomar» e «encerrar» do painel, ou digitados.
            "/analise" => {
                let (what, id) = arg.split_once(' ').unwrap_or((arg, ""));
                let done = match what {
                    "retomar" => crate::sessions::resume(self.cfg, &self.c, id.trim()),
                    "encerrar" => crate::sessions::close(self.cfg, &self.c, id.trim()),
                    _ => Err("use /analise retomar <id> ou /analise encerrar <id>".into()),
                };
                match done {
                    Ok(line) => self.note(Level::Dim, line),
                    Err(e) => self.note(Level::Warn, e.to_string()),
                }
                self.sessions_panel()?;
            }
            // O botão «cancelar» do painel, ou digitado.
            "/cancelar" => match agenda::cancel(self.cfg, arg) {
                Ok(line) => {
                    self.note(Level::Dim, line);
                    self.agenda()?;
                }
                Err(e) => self.note(Level::Warn, e.to_string()),
            },
            "/custo" => {
                crate::cost::count_recent(self.cfg, now);
                for l in cost_lines(&turns_today(self.cfg, now)?, self.spent) {
                    self.note(Level::Text, l);
                }
            }
            "/hoje" => {
                for l in today_lines(&self.c, self.cfg, now)? {
                    self.note(Level::Text, l);
                }
            }
            _ => {
                for l in HELP.lines() {
                    self.note(Level::Text, l);
                }
            }
        }
        Ok(false)
    }

    /// Roteia (ou usa a rota dada) e começa o turno; se a frente já tem um rodando, a mensagem espera
    /// na fila dela. O turno roda numa thread (`start`), e o motor segue recebendo mensagens.
    fn send(
        &mut self,
        text: &str,
        forced: Option<Route>,
        deep: bool,
        images: Vec<String>,
    ) -> Res<()> {
        let cfg = self.cfg;
        let now = time::now_ms();
        let moved = forced.is_some();
        // Na conversa de uma pesquisa que roda, a mensagem é para ela: entra na fila e vai na próxima
        // pausa, sem cérebro (com imagem, não: a pesquisa só recebe texto).
        if let (None, Some(o)) = (&forced, &self.opened)
            && o.kind == "pesquisa"
            && images.is_empty()
            && !text.trim_start().starts_with('@')
            && tasks::load(&tasks::path(cfg, &o.id)).is_ok_and(|s| s.task.state == "rodando")
        {
            match tasks::tell(cfg, &o.id, text) {
                Ok(line) => self.note(Level::Dim, line),
                Err(e) => self.note(Level::Warn, e.to_string()),
            }
            return Ok(());
        }
        let (route, body) = match (forced, &self.opened) {
            (Some(r), _) => (r, text.to_string()),
            // Na conversa de uma tarefa, o que não pede outra frente com `@` fica nela.
            (None, Some(o)) if !text.trim_start().starts_with('@') => (
                Route {
                    ws: o.id.clone(),
                    why: Why::Task,
                },
                text.to_string(),
            ),
            // Uma conversa só: não há roteador. `@frente` e `/mover` seguem valendo, para quem quer
            // separar um assunto; sem eles, tudo vai para a conversa principal.
            (None, _) => {
                let cur = self.current.as_ref().map(|(w, t)| (w.as_str(), *t));
                router::route(&fronts::sync(&self.c, cfg)?, text, cur, now)
            }
        };
        if self.opened.as_ref().is_some_and(|o| o.id != route.ws) {
            // Foi para outra frente: a conversa da tarefa fecha.
            self.opened = None;
        }
        // A conversa troca de frente: a de um turno há pouco que não é a da mensagem, ou a de antes
        // de um `@frente` sem texto.
        let came = self.came.take();
        let from = match self.here(now) {
            Some(h) if h != route.ws => Some(h),
            _ => came.filter(|(to, _)| *to == route.ws).map(|(_, f)| f),
        };
        self.current = Some((route.ws.clone(), now));
        if body.is_empty() && images.is_empty() {
            // Só `@frente`: troca a frente atual.
            self.came = from.map(|f| (route.ws.clone(), f));
            self.route_line(&route, None);
            self.front(&route.ws);
            return Ok(());
        }
        self.last = Some((body.clone(), images.clone()));
        self.last_round = Some((route.ws.clone(), body.clone(), None));
        // Se ela não entrar, o `/mover` não a leva com o uuid da anterior.
        self.last_id = None;
        self.last_id = Some(self.enter(route, body, images, deep, moved, from)?);
        Ok(())
    }

    /// Manda de novo a mensagem que a tela já tem com o uuid `id`.
    fn resend(
        &mut self,
        id: Option<String>,
        text: &str,
        route: Route,
        deep: bool,
        images: Vec<String>,
    ) -> Res<()> {
        self.resent = id;
        let sent = self.send(text, Some(route), deep, images);
        self.resent = None;
        sent
    }

    /// Uma linha da ficha (`In::Line` com `task`): vai para aquele trabalho ou pesquisa, como ele estiver, e
    /// a conversa principal, o cartão das teclas e o que o `/mover` alcança ficam como estão.
    fn aside(&mut self, id: &str, text: &str, pics: bool) -> Res<()> {
        if pics {
            return Err("aqui só vai texto: mande a imagem na conversa principal".into());
        }
        if text.is_empty() {
            return Ok(());
        }
        let (_, s) = tasks::by_id(self.cfg, id)?;
        if s.task.kind != "pesquisa" || s.task.state == "rodando" {
            return self.say_to(id, text);
        }
        self.out(Out::Mine {
            text: text.into(),
            id: self.line_id.clone(),
            images: vec![],
            ws: id.into(),
        });
        let route = Route {
            ws: id.into(),
            why: Why::Task,
        };
        self.enter(route, text.into(), vec![], false, false, None)?;
        Ok(())
    }

    /// Roda `f` com o que ele disser marcado como da conversa `ws`, se ela é a de uma ficha.
    fn about<T>(&mut self, ws: &str, f: impl FnOnce(&mut Self) -> T) -> T {
        let ws = match self.is_side(ws) {
            true => ws.to_string(),
            false => String::new(),
        };
        let before = std::mem::replace(&mut self.about, ws);
        let done = f(self);
        self.about = before;
        done
    }

    /// `ws` é a conversa de uma tarefa (o id leva `:`, que o nome de uma frente nunca tem), fora da
    /// principal: só a ficha a mostra.
    fn is_side(&self, ws: &str) -> bool {
        ws.contains(':') && self.opened.as_ref().is_none_or(|o| o.id != ws)
    }

    /// Grava a mensagem e a põe a andar na conversa dela: agora, ou na fila do turno que roda ali. Devolve
    /// o uuid dela na tela.
    fn enter(
        &mut self,
        route: Route,
        body: String,
        images: Vec<String>,
        deep: bool,
        moved: bool,
        from: Option<String>,
    ) -> Res<String> {
        // Gravada antes de tudo: daqui em diante ela não se perde.
        let id = self.line_id.take().map_or_else(brain::uuid, Ok)?;
        let n = requests::add(&self.c, &id, &route.ws, &body, &images, deep)?;
        let shown = self.resent.take().unwrap_or_else(|| id.clone());
        if shown != id {
            requests::born(&self.c, &shown, &id, requests::SAME, "")?;
        }
        let w = Waiting {
            n,
            id,
            route,
            body,
            images,
            deep,
            moved,
            again: false,
            from,
            back: None,
            joins: None,
        };
        self.place(w)?;
        Ok(shown)
    }

    /// O turno que responde o pedido `n` da frente `ws`: o que ele abriu, ou o que o leu no meio.
    fn answering(&self, ws: &str, n: i64) -> Option<&Running> {
        let id = self.queue.iter().find(|w| w.n == n).map(|w| &w.id);
        self.running.values().find(|r| {
            r.ws == ws
                && (r.n == n || id.is_some_and(|id| r.inbox.lock().unwrap().read.contains(id)))
        })
    }

    /// Os pedidos que os turnos da frente `ws` respondem agora, também os que eles leram no meio.
    fn under_way(&self, ws: &str) -> Vec<i64> {
        let mut all: Vec<i64> = (self.running.values().filter(|r| r.ws == ws).map(|r| r.n))
            .chain(
                (self.queue.iter())
                    .filter(|w| w.route.ws == ws && !self.unread(w))
                    .map(|w| w.n),
            )
            .collect();
        all.sort_unstable();
        all
    }

    /// Os pedidos da frente `ws` que esperam na fila na frente do `n`.
    fn ahead(&self, ws: &str, n: i64) -> Vec<i64> {
        (self.queue.iter())
            .filter(|q| q.route.ws == ws && q.n < n && self.in_line(q))
            .map(|q| q.n)
            .collect()
    }

    /// A mensagem pode começar agora: na conversa principal da frente, se ela está livre, ou numa cópia dela, ao
    /// lado, até `TOGETHER` respostas ao mesmo tempo. A conversa de uma tarefa é um assunto só, a volta de uma
    /// análise continua a conversa principal, e o `agy` não copia uma conversa.
    fn room(&self, w: &Waiting) -> bool {
        let ws = &w.route.ws;
        // Ela segue um pedido que ainda roda, ou que espera a vez: vai depois dele.
        let follows = |n| self.answering(ws, n).is_some() || self.ahead(ws, w.n).contains(&n);
        if self.offline.is_some() || w.joins.is_some_and(follows) {
            return false;
        }
        if !self.running.values().any(|r| r.ws == *ws) {
            return true;
        }
        (self.running.len() < TOGETHER || self.sorts(w))
            && (!self.running.contains_key(ws)
                || w.back.is_none()
                    && !ws.contains(':')
                    && self.cfg.backend == crate::config::Backend::Claude)
    }

    /// Sem vaga, a mensagem de uma frente ocupada ainda abre uma cópia, uma por vez, que só diz de quem ela é: o «não»
    /// chega a quem responde, e o outro assunto espera na fila.
    fn sorts(&self, w: &Waiting) -> bool {
        self.running.len() >= TOGETHER
            && w.back.is_none()
            && w.joins != Some(0)
            && !self.running.values().any(|r| r.sorting)
            && self.under_way(&w.route.ws).iter().any(|o| *o < w.n)
    }

    /// A mensagem entra na fila no lugar dela: a que volta de um turno que não a respondeu chegou antes das outras.
    fn line_up(&mut self, w: Waiting) {
        let at = self.queue.iter().position(|q| q.n > w.n);
        self.queue.insert(at.unwrap_or(self.queue.len()), w);
    }

    /// Começa a mensagem, ou a põe na fila da conversa dela.
    fn place(&mut self, w: Waiting) -> Res<()> {
        let ws = w.route.ws.clone();
        if !self.room(&w) {
            // Sem conseguir oferecer, ela espera a vez na fila.
            let soon = self.offer(&w).unwrap_or(false);
            // Quem escreve está à espera: a próxima conferência pode estar a 5 min.
            if self.offline.is_some() {
                self.probe();
            }
            self.line_up(w);
            self.queued();
            if !self.is_side(&ws) {
                self.front(&ws);
            }
            let ahead = self.queue.iter().filter(|q| q.route.ws == ws).count();
            let full = self.running.len() >= TOGETHER;
            self.note(
                Level::Dim,
                match ahead {
                    _ if soon => {
                        "na fila: ele a lê na próxima pausa, ou logo que terminar".to_string()
                    }
                    _ if self.offline.is_some() => {
                        "na fila: sem rede, vai sozinha quando ela voltar".to_string()
                    }
                    _ if full => format!(
                        "na fila: já respondo a {TOGETHER} ao mesmo tempo, e ela começa quando uma terminar"
                    ),
                    0 | 1 => "na fila: vai quando o anterior terminar".to_string(),
                    n => format!("na fila: vai quando os {n} antes dela terminarem"),
                },
            );
            return Ok(());
        }
        self.start(w)
    }

    /// Começa o que já pode começar da fila (`room`), na ordem. Sem rede, nada sai: o
    /// leme confere de tempo em tempo (`probe`), e quando ela volta tudo segue.
    fn drain(&mut self) {
        self.probed();
        // Quem descobre que a rede voltou é a conferência, e não uma mensagem da fila: o Claude Code grava a
        // mensagem na conversa antes de conseguir enviá-la, e cada tentativa deixaria mais uma cópia lá.
        if let Some(since) = self.offline {
            // O `agy` guarda uma conversa a cada conferência: quase sempre quem a pede é a olhada no GitHub
            // (`waiting_panel`).
            let rare = self.cfg.backend == crate::config::Backend::Agy;
            if self.tried.elapsed() >= probe_every(time::now_ms() - since, rare) {
                self.probe();
            }
            return;
        }
        while let Some(i) = self
            .queue
            .iter()
            .position(|w| self.unread(w) && self.room(w))
        {
            let Some(w) = self.queue.remove(i) else { break };
            self.queued();
            let ws = w.route.ws.clone();
            self.about(&ws, |c| {
                if let Err(e) = c.start(w) {
                    c.note(Level::Warn, format!("erro: {e}"));
                }
            });
        }
        // O pedido que ela seguia na fila começou, ou outro turno o leu: ela vai a quem o responde.
        for w in &self.queue {
            let to = w.joins.and_then(|n| self.answering(&w.route.ws, n));
            if to.is_some_and(|r| !r.inbox.lock().unwrap().offered.contains(&w.id)) {
                // Sem conseguir oferecer, ela espera a vez na fila.
                let _ = self.offer(w);
            }
        }
    }

    /// «Tentar de novo» na mensagem `id`, que a tela já tem: ela vai outra vez, com a mesma identidade.
    fn again(&mut self, id: &str) -> Res<()> {
        // O segundo clique já não a acha.
        let Some(r) = requests::retry(&self.c, id)? else {
            return Ok(());
        };
        self.fated.remove(id);
        self.out(Out::Fate {
            id: id.into(),
            fate: String::new(),
            note: String::new(),
            to: vec![],
        });
        let w = Waiting::kept(r, false);
        // A frente em que o operador está não muda: o clique é numa mensagem que pode ser de outra.
        let ws = w.route.ws.clone();
        self.about(&ws, |c| c.place(w))
    }

    /// O turno que parou sem rede e sem pedir nenhuma ação: a mensagem que o abriu, e as que ele leu no meio,
    /// voltam ao começo da fila e vão sozinhas quando a rede voltar. A volta de uma análise continua gravada na
    /// tarefa, e a próxima passada a põe na fila de novo (`analyses`).
    fn wait_for_network(&mut self, e: Ended, b: Brain, heard: VecDeque<Waiting>) -> Res<()> {
        let (asked, session) = (b.asked.clone(), b.session.clone());
        b.kill();
        // O que ele leu de outras pessoas continua na conversa, que se retoma.
        let run = self.cfg.data_dir.join("run");
        let marked = actions::keep(&run, &session, actions::Kept::in_turn(&e.turn));
        // Parado por aqui, quem disse que não há rede foi a conferência. Ou há, e só a conexão dele morreu.
        if !e.out.as_ref().is_ok_and(|o| o.cut) {
            self.network(false);
            self.tried = Instant::now();
        }
        // Uma falha do banco aqui não tira a mensagem da fila.
        let mut kept = marked.and(requests::undo(&self.c, &e.turn["destinos"]));
        for w in heard {
            kept = kept.and(requests::unread(&self.c, w.n));
            self.line_up(Waiting { again: true, ..w });
        }
        match e.back {
            Some(task) => {
                self.unspent(&task)?;
                self.recorded.remove(&format!("volta {task}"));
            }
            None => {
                kept = kept.and(requests::unread(&self.c, e.n));
                let own = self.unanswered(&e, true, None)?;
                self.line_up(own);
            }
        }
        if let Err(e) = kept {
            self.note(Level::Warn, format!("erro nos pedidos: {e}"));
        }
        self.queued();
        // A resposta atrasada de antes, que chegou nele, não depende da rede.
        match e.out.ok().and_then(|o| o.late) {
            Some(late) => self.continuation(&e.ws, &asked, &session, &late),
            None => Ok(()),
        }
    }

    /// A mensagem que abriu um turno que não a respondeu, para outro.
    fn unanswered(&self, e: &Ended, again: bool, joins: Option<i64>) -> Res<Waiting> {
        let own = requests::these(&self.c, &[e.n])?.pop();
        Ok(Waiting {
            n: e.n,
            id: own.map(|r| r.id).unwrap_or_default(),
            route: Route {
                ws: e.ws.clone(),
                why: Why::Sticky,
            },
            body: e.body.clone(),
            images: e.images.clone(),
            deep: e.deep,
            moved: e.moved,
            again,
            from: None,
            back: None,
            joins,
        })
    }

    /// O cérebro disse que a mensagem é do que outro turno já responde (`brain::JOIN`): ela vai para ele, que a lê na
    /// próxima pausa, ou começa quando ele acabar. Este não respondeu nada e não conta.
    fn join(&mut self, e: Ended, mut b: Brain, out: &TurnOut, heard: VecDeque<Waiting>) -> Res<()> {
        self.spent += out.cost;
        let to = (out.joins.flatten().filter(|n| b.beside.contains(n)))
            .or_else(|| b.beside.last().copied());
        let (asked, session) = (b.asked.clone(), b.session.clone());
        let run = self.cfg.data_dir.join("run");
        let mut kept = actions::keep(&run, &session, actions::Kept::in_turn(&e.turn))
            .and(requests::undo(&self.c, &e.turn["destinos"]))
            .and(requests::unread(&self.c, e.n));
        if e.key == e.ws && !out.stray {
            // A conversa principal segue de onde está: as trocas que ela não tinha visto já entraram nela.
            kept = kept.and(brain::save(self.cfg, &self.c, &b, e.now));
            b.seen = Some(e.now);
            self.pool.brains.push(b);
        } else {
            b.kill();
        }
        for w in heard {
            kept = kept.and(requests::unread(&self.c, w.n));
            self.line_up(w);
        }
        if let Err(e) = kept {
            self.note(Level::Warn, format!("erro nos pedidos: {e}"));
        }
        if let Some(late) = &out.late {
            self.continuation(&e.ws, &asked, &session, late)?;
        }
        let w = self.unanswered(&e, !out.before.is_empty(), to)?;
        let ws = e.ws;
        self.about(&ws, |c| c.place(w))
    }

    /// O que ficou por responder de quando o leme fechou volta à fila: ao abrir, e a cada passada, porque
    /// o núcleo de antes pode ainda estar saindo.
    fn pick_up(&mut self, opening: bool) -> Res<()> {
        let left = requests::left(&self.c, opening)?;
        for r in &left {
            self.queue.push_back(Waiting::kept(r.clone(), true));
        }
        self.asking()?;
        if left.is_empty() {
            return Ok(());
        }
        self.queued();
        let what = match left.len() {
            1 => "1 pedido ficou por responder quando o leme fechou: sigo com ele agora".into(),
            n => format!(
                "{n} pedidos ficaram por responder quando o leme fechou: sigo com eles agora"
            ),
        };
        self.note(Level::Dim, what);
        self.drain();
        Ok(())
    }

    /// As análises que acabaram: cada uma volta ao cérebro num turno do mesmo pedido, e é nele que o
    /// operador recebe a resposta. As de outro leme aberto são dele.
    fn analyses(&mut self) -> Res<()> {
        let cfg = self.cfg;
        for s in tasks::all(cfg) {
            let (Some(w), Some(ws)) = (&s.espera, &s.task.ws) else {
                continue;
            };
            if self.recorded.contains(&format!("volta {}", s.task.id)) || !ours(&s) {
                continue;
            }
            let path = tasks::path(cfg, &s.task.id);
            let (text, step) = match crate::sessions::ended(cfg, &self.c, &path, &s) {
                Ok(Some(back)) => back,
                Ok(None) => continue,
                // Uma que deu errado não segura as outras nem o painel.
                Err(e) => {
                    let said = format!("erro na análise «{}»: {e}", s.task.title);
                    self.about(ws, |c| c.note(Level::Warn, said));
                    continue;
                }
            };
            let asked = requests::asked_with(&self.c, ws, &w.ordem, s.task.started_at)?;
            let (Some(r), true) = (asked, w.idas < requests::RETRIES) else {
                self.gave_up(&s.task)?;
                continue;
            };
            tasks::edit(&path, |s| {
                if let Some(w) = &mut s.espera {
                    w.idas += 1;
                }
                Ok(())
            })?;
            let text = format!(
                "[leme · acabou a análise do pedido {} do operador («{}»). Responda a ele agora, com o que \
                 ela trouxe; o que você já disse, não repita]\n\n{text}",
                r.n,
                context::cut(&r.text, 400),
            );
            self.come_back(&s.task.id, ws, r, text, step, None);
        }
        Ok(())
    }

    /// A volta da tarefa `task` na fila, como um turno do pedido `r`, com `text` no lugar da mensagem.
    /// `said`: o que vale como palavra do operador no turno, se não é a mensagem inteira.
    fn come_back(
        &mut self,
        task: &str,
        ws: &str,
        r: requests::Request,
        text: String,
        step: Value,
        said: Option<String>,
    ) {
        self.recorded.insert(format!("volta {task}"));
        self.queue.push_back(Waiting {
            n: r.n,
            id: r.id,
            route: Route {
                ws: ws.to_string(),
                why: Why::Sticky,
            },
            body: r.text,
            images: vec![],
            deep: false,
            moved: true,
            again: tasks::load(&tasks::path(self.cfg, task)).is_ok_and(|s| s.refazer),
            from: None,
            back: Some(Back {
                task: task.to_string(),
                text,
                step,
                said,
            }),
            joins: None,
        });
        self.drain();
    }

    /// O passo que o operador pediu para depois de um trabalho (`Task::depois`): pronto o trabalho, volta
    /// ao cérebro num turno do mesmo pedido, como a análise. Parado, com falha, em parte ou perguntando,
    /// o passo espera ele acabar de verdade.
    fn after_job(&mut self, s: &tasks::Saved) -> Res<()> {
        let (cfg, t) = (self.cfg, &s.task);
        let (Some(_), Some(ws), "pronto") = (&t.depois, &t.ws, t.state.as_str()) else {
            return Ok(());
        };
        if self.recorded.contains(&format!("volta {}", t.id)) || !ours(s) {
            return Ok(());
        }
        // De um pedido que abriu mais de um, o passo espera todos.
        let siblings = tasks::siblings(cfg, t);
        // Segura o que ainda roda, e o que parou com o passo: o que já o passou à etapa seguinte, não.
        let waits = |o: &tasks::Task| {
            o.ended_at.is_none() || o.depois.is_some() && o.state != "pronto" && o.left.is_none()
        };
        // E um só o leva, o de menor id entre os que o têm: senão cada um abriria o seu turno.
        let first = |o: &tasks::Task| o.depois.is_some() && o.state == "pronto" && o.id < t.id;
        if siblings.iter().any(|o| waits(&o.task) || first(&o.task)) {
            return Ok(());
        }
        let asked = match &t.from {
            Some(id) => requests::number(&self.c, id)?,
            None => None,
        };
        let asked = match asked {
            Some(n) => requests::these(&self.c, &[n])?.pop(),
            None => None,
        };
        let (Some(r), true) = (asked, s.idas_depois < requests::RETRIES) else {
            return self.gave_up(t);
        };
        // Uma vez só, também com dois leme abertos: quem leva marca.
        let path = tasks::path(cfg, &t.id);
        let mine = tasks::edit(&path, |s| {
            let free = ours(s) && s.task.depois.is_some();
            if free {
                s.nucleo = Some(std::process::id());
                s.idas_depois += 1;
            }
            Ok(free)
        })?;
        if !mine {
            return Ok(());
        }
        // Os passos diferentes dos que a mesma mensagem abriu vão juntos.
        let mut steps: Vec<&str> = (std::iter::once(t).chain(siblings.iter().map(|o| &o.task)))
            .filter_map(|t| t.depois.as_deref())
            .collect();
        steps.sort_unstable();
        steps.dedup();
        let step = steps.join("\n");
        let brought: Vec<String> = std::iter::once(t)
            .chain(siblings.iter().map(|o| &o.task))
            .map(|t| {
                let said = t
                    .text
                    .as_deref()
                    .or(t.summary.as_deref())
                    .unwrap_or_default();
                let ask = (t.ask.as_deref())
                    .map(|q| format!("\nFicou uma pergunta dele: {q}"))
                    .unwrap_or_default();
                format!(
                    "## «{}» ({}, id {})\n{}{ask}",
                    t.title,
                    t.state,
                    t.id,
                    context::cut(said, 6000)
                )
            })
            .collect();
        let text = format!(
            "[leme · terminou o que o pedido {} do operador pôs para rodar («{}»). No mesmo pedido ele disse \
             o que fazer depois: «{step}». Faça agora só esse passo, com o que veio abaixo, sem repetir o \
             resultado, que ele já vê. O que sai para outras pessoas vira cartão; não comece outro trabalho. \
             Se nesta conversa ele já fez o passo ou desistiu dele, não faça e diga isso em uma linha. Se uma \
             pergunta que ficou muda o passo, pergunte antes]\n\n{}",
            r.n,
            context::cut(&r.text, 400),
            brought.join("\n\n")
        );
        // No arquivo do turno, a palavra do operador é só o passo: a mensagem antiga, inteira, não vale de
        // novo como ordem de parar, agendar nem guardar.
        self.come_back(&t.id, ws, r, text, Value::Null, Some(step));
        Ok(())
    }

    /// O operador já teve a resposta da análise da tarefa `id`, ou o passo de depois dela, ou desistiu.
    fn answered(&self, id: &str) -> Res<()> {
        let path = tasks::path(self.cfg, id);
        let task = tasks::load(&path)?.task;
        // O passo de depois foi um só para os trabalhos do mesmo pedido.
        if task.depois.is_some() {
            for o in tasks::siblings(self.cfg, &task) {
                tasks::edit(&tasks::path(self.cfg, &o.task.id), |s| {
                    s.task.depois = None;
                    Ok(())
                })?;
            }
        }
        tasks::edit(&path, |s| {
            s.espera = None;
            s.refazer = false;
            s.task.depois = None;
            Ok(())
        })
    }

    /// Não deu para responder com a análise `t`: ela não volta mais, e a tela diz.
    fn gave_up(&mut self, t: &tasks::Task) -> Res<()> {
        self.answered(&t.id)?;
        let said = match t.depois {
            Some(_) => format!(
                "«{}» terminou, e não consegui fazer o que você pediu para depois: peça de novo",
                t.title
            ),
            None => format!(
                "a análise «{}» acabou, e não consegui responder com ela: peça de novo",
                t.title
            ),
        };
        let ws = t.ws.as_deref().unwrap_or_default();
        self.about(ws, |c| c.note(Level::Warn, said));
        Ok(())
    }

    /// A ida da análise `id` que não conta: a falha foi do Claude, ou o leme fechou antes de ela responder.
    /// A que derruba o leme não passa por aqui, e por isso não volta para sempre.
    fn unspent(&self, id: &str) -> Res<()> {
        tasks::edit(&tasks::path(self.cfg, id), |s| {
            match &mut s.espera {
                Some(w) => w.idas -= 1,
                None => s.idas_depois -= 1,
            }
            Ok(())
        })
    }

    /// O turno que traria a resposta da análise `id` falhou: o que ela trouxe continua gravado, e volta
    /// depois do próximo turno que der certo. Gastas as idas dela, não volta.
    fn hold(&mut self, id: String, passing: bool) -> Res<()> {
        if passing {
            self.unspent(&id)?;
        }
        let s = tasks::load(&tasks::path(self.cfg, &id))?;
        if s.espera.as_ref().map_or(s.idas_depois, |w| w.idas) >= requests::RETRIES {
            return self.gave_up(&s.task);
        }
        self.held.push(id);
        let kept = match s.espera {
            Some(_) => {
                "guardei o que a análise trouxe: respondo com ela depois da sua próxima mensagem que \
                 der certo"
            }
            None => {
                "guardei o que você pediu para depois: faço depois da sua próxima mensagem que der certo"
            }
        };
        self.note(Level::Warn, kept.to_string());
        Ok(())
    }

    /// Os pedidos que esperam o operador, para a tela, quando mudam.
    fn asking(&mut self) -> Res<()> {
        let now = requests::waiting(&self.c)?;
        if now != self.asks {
            self.asks.clone_from(&now);
            self.out(Out::Asking { items: now });
        }
        Ok(())
    }

    /// Oferece a mensagem ao turno que responde o pedido a que ela se junta, ou ao da conversa da tarefa dela: ele a
    /// lê na próxima pausa. Diz se ofereceu (o `agy` não recebe mensagem no meio).
    fn offer(&self, w: &Waiting) -> Res<bool> {
        let (cfg, ws) = (self.cfg, &w.route.ws);
        let to = match w.joins {
            Some(n) => self.answering(ws, n),
            None => self.running.get(ws).filter(|_| ws.contains(':')),
        };
        let Some(r) = to else {
            return Ok(false);
        };
        if cfg.backend != crate::config::Backend::Claude {
            return Ok(false);
        }
        // A que já parou no meio espera a vez: só um turno dela manda conferir antes o que foi feito (`HALFWAY`).
        if (requests::these(&self.c, &[w.n])?.pop()).is_some_and(|r| r.read) {
            return Ok(false);
        }
        let now = time::minute(time::now_ms(), cfg.tz_hours);
        let deep = if w.deep { FUNDO } else { "" };
        let note = requests::between(w.n, r.n, &now[11..]);
        let text = format!("{}\n\n{deep}\n{note}", w.body);
        let from = requests::origin(&self.c, w.n)?;
        let extra = brain::Extra {
            id: w.id.clone(),
            from,
            said: w.body.clone(),
            images: w.images.clone(),
            content: images::content(&text, &images::blocks(cfg, &w.images)?),
        };
        let mut inbox = r.inbox.lock().unwrap();
        inbox.offered.push(w.id.clone());
        inbox.waiting.push_back(extra);
        Ok(true)
    }

    /// Nenhum turno que roda leu esta mensagem. A volta de uma análise tem o mesmo id da mensagem que
    /// a pediu, e ninguém a leu.
    fn unread(&self, w: &Waiting) -> bool {
        w.back.is_some()
            || !(self.running.values()).any(|r| r.inbox.lock().unwrap().read.contains(&w.id))
    }

    /// Uma mensagem do operador que espera na fila. A que volta com a análise já foi respondida uma vez.
    fn in_line(&self, w: &Waiting) -> bool {
        w.back.is_none() && self.unread(w)
    }

    /// Diz algo a um trabalho: a mensagem fica na conversa dele, à vista na hora, e o acompanhamento a
    /// leva (`agents::deliver`). Só a que não entrou vira nota, com o texto, para não se perder.
    fn say_to(&mut self, id: &str, text: &str) -> Res<()> {
        if self.unstick(id, text) {
            return Ok(());
        }
        if let Err(e) = tasks::tell(self.cfg, id, text) {
            // A longa demais já está na conversa, com o motivo.
            let text = crate::redact::redact(text.trim());
            let kept = tasks::told(&tasks::path(self.cfg, id))
                .last()
                .is_some_and(|m| m.error.is_some() && m.text == text);
            if !kept {
                self.note(Level::Warn, format!("{e}. A sua mensagem era: {text}"));
            }
        }
        // A passada olha todas as tarefas: o aviso de outra não é desta conversa.
        self.about("", |c| c.tasks())
    }

    /// A conversa de cada trabalho aberto, na principal e na ficha, quando mudou.
    fn talk(&mut self) {
        let mut ids: Vec<String> = (self.opened.iter().map(|o| &o.id))
            .chain(self.side.iter().map(|(id, _)| id))
            .cloned()
            .collect();
        ids.dedup();
        self.talked.retain(|id, _| ids.contains(id));
        self.hearing = false;
        for id in ids {
            let Ok((path, s)) = tasks::by_id(self.cfg, &id) else {
                continue;
            };
            if s.task.kind != "trabalho" {
                continue;
            }
            let mut items = tasks::talk(&path, &s);
            // O registro só se relê enquanto há o que esperar: ele roda, ou o operador falou por último.
            if s.task.state == "rodando" || agents::awaits(&items, time::now_ms()) {
                self.hearing = true;
                agents::listen(self.cfg, &mut self.ears, &path, &s);
                items = tasks::talk(&path, &s);
            }
            if self.talked.get(&id) != Some(&items) {
                self.talked.insert(id.clone(), items.clone());
                self.out(Out::Talk { id, items });
            }
        }
    }

    /// A ficha aberta ao lado, quando mudou. A que não abre se diz uma vez, e fecha.
    fn beside(&mut self) {
        let Some((id, sent)) = self.side.take() else {
            return;
        };
        let (task, note) = match tasks::by_id(self.cfg, &id) {
            Ok((_, s)) if s.task.kind == "trabalho" => {
                let deaf = tasks::hears(self.cfg, &s).err().map(|e| e.to_string());
                (Some(Opened::of(&s, String::new())), deaf)
            }
            Ok((_, s)) if s.task.kind == "pesquisa" => (Some(Opened::of(&s, String::new())), None),
            // Uma ação não tem conversa: o que há para ver dela já está na tarefa.
            Ok((_, s)) if s.task.proposal.is_some() => (None, None),
            Ok((_, s)) => {
                let why = format!("«{}» não tem uma conversa para abrir", s.task.title);
                (None, Some(why))
            }
            Err(_) => (
                None,
                Some("não achei este trabalho neste computador".into()),
            ),
        };
        let open = task.is_some();
        let now = Out::Side {
            id: id.clone(),
            task,
            note,
        };
        if sent.as_ref() != Some(&now) {
            self.out(now.clone());
        }
        self.side = open.then_some((id, Some(now)));
    }

    /// «Tentar de novo» ou «cancelar» num trabalho que não passou do aviso de abertura: numa thread,
    /// porque o CLI leva segundos. Devolve se era isso.
    fn unstick(&self, id: &str, text: &str) -> bool {
        if !tasks::stuck(self.cfg, id) || ![agents::RETRY, agents::GIVE_UP].contains(&text.trim()) {
            return false;
        }
        let (cfg, tx) = (self.cfg.clone(), self.tx.clone());
        let (id, text) = (id.to_string(), text.to_string());
        let ws = self.about.clone();
        std::thread::spawn(move || {
            let (level, text) = match tasks::tell(&cfg, &id, &text) {
                Ok(line) => (Level::Dim, line),
                Err(e) => (Level::Warn, e.to_string()),
            };
            tx.send(Out::Note { level, text, ws });
        });
        true
    }

    /// A fila mudou: a tela mostra a de agora, sem as que o turno já leu. Essas ficam marcadas no banco: se
    /// o núcleo cair, elas voltam com o aviso de conferir o que já foi feito.
    fn queued(&mut self) {
        for w in self.queue.iter().filter(|w| !self.unread(w)) {
            if let Err(e) = requests::read(&self.c, w.n) {
                eprintln!("leme: não marquei o pedido {} como lido: {e}", w.n);
            }
        }
        let items: Vec<Queued> = (self.queue.iter())
            .filter(|w| self.in_line(w))
            .map(|w| Queued {
                id: requests::origin(&self.c, w.n).ok(),
                ws: w.route.ws.clone(),
                text: match (w.body.is_empty(), w.images.len()) {
                    (true, 1) => "uma imagem".into(),
                    (true, n) => format!("{n} imagens"),
                    _ => w.body.clone(),
                },
            })
            .collect();
        self.shown = items.len();
        self.out(Out::Queue { items });
    }

    /// `/mover` com a mensagem ainda na fila: ela mesma troca de frente. Mandada de novo, seriam dois pedidos
    /// iguais, e os dois agiriam. `false` se ela já saiu da fila.
    fn move_queued(&mut self, to: &str) -> Res<bool> {
        let Some(last) = &self.last_id else {
            return Ok(false);
        };
        let at = self.queue.iter().position(|w| {
            self.in_line(w) && requests::origin(&self.c, w.n).is_ok_and(|id| id == *last)
        });
        let Some(at) = at else {
            return Ok(false);
        };
        let (id, ws) = (&self.queue[at].id, self.queue[at].route.ws.clone());
        // Oferecida a um turno que roda lá, ela tem de sair da caixa dele antes de ele a ler.
        if let Some(r) =
            (self.running.values()).find(|r| r.inbox.lock().unwrap().offered.contains(id))
        {
            let mut inbox = r.inbox.lock().unwrap();
            let before = inbox.waiting.len();
            inbox.waiting.retain(|m| m.id != *id);
            if inbox.waiting.len() == before && inbox.offered.contains(id) {
                drop(inbox);
                self.note(
                    Level::Warn,
                    format!("ela já está indo para «{ws}»: espere a resposta e mova de novo"),
                );
                return Ok(true);
            }
        }
        let Some(mut w) = self.queue.remove(at) else {
            return Ok(false);
        };
        requests::change(&self.c, w.n, to)?;
        let now = time::now_ms();
        w.from = self.here(now).filter(|h| h != to);
        w.route = Route {
            ws: to.into(),
            why: Why::Moved,
        };
        w.moved = true;
        w.joins = None;
        self.opened = None;
        self.current = Some((to.into(), now));
        self.last_round = Some((to.into(), w.body.clone(), None));
        self.place(w)?;
        Ok(true)
    }

    /// `/mover` e «voltar para …»: a rodada da mensagem que foi para a frente errada deixa de ser
    /// dela, e com ela o canal e o fio que ensinou. Com a rodada já gravada, pelo id (no banco e no
    /// log, que o `rebuild` aplica por último); com o turno ainda sem rodada (rodando, na fila),
    /// anota para a gravar sem frente.
    fn unlearn_last(&mut self, to: &str) -> Res<()> {
        let Some((ws, body, id)) = self.last_round.take() else {
            return Ok(());
        };
        if ws == to {
            return Ok(());
        }
        match id {
            Some(id) => {
                db::unassign_round(&self.c, &id)?;
                let mut log = Log::new(self.cfg.data_dir.join("log"));
                log.append(time::now_ms(), &db::regroup_log(&id, time::now_ms()))?;
                log.sync()?;
            }
            None => {
                self.unlearn.insert((ws, body));
            }
        }
        Ok(())
    }

    /// A frente do último turno, se ele foi há pouco (a janela do roteador).
    fn here(&self, now: i64) -> Option<String> {
        self.current
            .as_ref()
            .filter(|(_, at)| now - at < router::STICKY_MS)
            .map(|(ws, _)| ws.clone())
    }

    /// A linha da rota; `back` é a frente de onde a conversa saiu, se o operador não pediu a troca.
    fn route_line(&self, r: &Route, back: Option<&str>) {
        self.out(Out::Route {
            ws: r.ws.clone(),
            why: r.why_text(),
            // A conversa de sempre, sem troca nenhuma, não se anuncia.
            line: match r.why == Why::Sticky && r.ws == fronts::GERAL {
                true => String::new(),
                false => r.line(),
            },
            back: back.map(str::to_string),
        });
    }

    /// Começa o turno da mensagem. O que não começou fica à vista, com o motivo: sem isso ele sumiria agora
    /// e rodaria sozinho na próxima abertura, com o operador já tendo pedido de novo. A volta de uma análise
    /// fica guardada (`hold`).
    fn start(&mut self, w: Waiting) -> Res<()> {
        let (n, back) = (w.n, w.back.as_ref().map(|b| b.task.clone()));
        let done = self.open_turn(w);
        if let Err(e) = &done {
            self.not_begun(n, back, &e.to_string())?;
        }
        done
    }

    fn not_begun(&mut self, n: i64, back: Option<String>, why: &str) -> Res<()> {
        match back {
            Some(task) => self.hold(task, true),
            None => {
                let why = format!("não comecei: {}", plain_error(why));
                requests::close(&self.c, n, requests::WAITS, &why)?;
                self.asking()
            }
        }
    }

    /// Monta L1/L3, abre o turno da frente e o roda numa thread, que sobe o cérebro dela se preciso e devolve
    /// o cérebro e o resultado por `ended`. Com a conversa principal ocupada, ele roda numa cópia dela, ao lado.
    fn open_turn(&mut self, w: Waiting) -> Res<()> {
        let cfg = self.cfg;
        let sorting = self.sorts(&w);
        let Waiting {
            n,
            id: _,
            route,
            body,
            images,
            deep,
            moved,
            again,
            from,
            back,
            joins: _,
        } = w;
        self.late()?;
        let now = time::now_ms();
        // «voltar» só quando a troca não foi pedida: o roteador, ou o cérebro com `[rota: x]`.
        let asked = matches!(route.why, Why::Explicit | Why::Moved | Why::Task);
        if back.is_none() && !self.is_side(&route.ws) {
            self.route_line(&route, from.as_deref().filter(|_| !asked));
        }
        // A frente da tela muda com a mensagem, não com a da fila que começa depois.
        if self.current.as_ref().is_some_and(|(c, _)| *c == route.ws) {
            self.front(&route.ws);
        }
        let ws = route.ws;
        // O modelo da conversa; o `pensar_fundo` sobe para o forte no turno difícil.
        let model = cfg.model.clone();
        let busy = self.running.get(&ws);
        let lent = busy.map(|r| r.rules.clone());
        let busy = busy.map(|r| (r.root.clone(), r.now));
        let warm = match &busy {
            Some(_) => None,
            None => self.pool.take(cfg, &ws, &model),
        };
        // `root`: a conversa gravada de onde ele parte. A cópia leva o que a principal já leu, também no turno que
        // roda agora; sem conversa gravada (é o primeiro turno dela), vai uma nova, com as últimas trocas.
        let (session, was, root) = match (&warm, busy) {
            (Some(b), _) => (b.session.clone(), b.seen, Some(b.session.clone())),
            (None, Some((root, began))) => (brain::uuid()?, root.as_ref().map(|_| began), root),
            (None, None) => {
                let (session, was) = brain::session(cfg, &self.c, &ws)?;
                (session.clone(), was, was.map(|_| session))
            }
        };
        let slot = match self.running.contains_key(&ws) {
            true => lane(&ws, n),
            false => ws.clone(),
        };
        let others = self.under_way(&ws);
        let ahead = self.ahead(&ws, n);
        let run = cfg.data_dir.join("run");
        let fresh = was.is_none();
        // A conversa de uma tarefa: o cérebro começa sabendo a pergunta e o resultado inteiro; o
        // resultado que leu a web contamina cada turno dela. A conversa principal leva só as trocas
        // que a sessão não viu: o resto do contexto é o da própria sessão, que o CLI compacta.
        let task = tasks::load(&tasks::path(cfg, &ws)).ok();
        // O começo da mensagem de uma sessão nova, e o de uma que continua. Se a retomada falhar, o
        // turno vai de novo numa sessão nova, com o começo dela.
        let l1 = match &task {
            Some(t) => context::task_l1(&self.c, t, cfg.tz_hours)? + "\n",
            None => String::new(),
        };
        let (mut head, mut since, mut anew) = (String::new(), was, String::new());
        let mut anew_since = was;
        // As conversas de onde vem o que o cérebro terá à vista: a que continua e as das trocas que vão
        // no começo, também as da sessão nova que a retomada que falha abriria.
        let mut from: Vec<String> = Vec::new();
        from.extend(root.clone().filter(|_| !fresh));
        match &task {
            None => {
                let own = root.as_deref().unwrap_or(&session);
                let (text, oldest, theirs) = context::unseen(&self.c, own, was, cfg.tz_hours)?;
                head += &text;
                from.extend(theirs);
                since = since.or(oldest);
                if !fresh {
                    let (text, oldest, theirs) = context::unseen(&self.c, "", None, cfg.tz_hours)?;
                    anew = text;
                    from.extend(theirs);
                    // A sessão nova leva as marcas desde a troca mais antiga que vai junto.
                    anew_since = oldest.or(since);
                }
            }
            Some(_) if fresh => head += &l1,
            Some(_) => anew = l1,
        }
        if task.is_some() {
            from.extend(context::sessions_of(&self.c, &ws)?);
        }
        let mut prompt = match &back {
            None => body.clone(),
            Some(b) => b.text.clone(),
        };
        prompt += "\n\n";
        if deep {
            prompt += FUNDO;
            prompt += "\n\n";
        }
        prompt += &format!("[leme · agora {}]", time::minute(now, cfg.tz_hours));
        let rules = crate::rules::for_chat(cfg);
        // A sessão nova já nasce com as de agora.
        let known = match warm.as_ref().map(|b| &b.rules).or(lent.as_ref()) {
            Some(had) if !fresh => *had == rules,
            _ => fresh || rules.is_empty(),
        };
        if !known {
            // Vale a última lista da conversa, e não a do prompt: por isso a retomada, que pode ter uma
            // antiga, a recebe de novo (`Brain::rules`).
            prompt += "\n\n[leme · as regras de trabalho que valem agora, no lugar de qualquer lista \
                       anterior:]\n";
            prompt += &rules;
        }
        // O que as tarefas em segundo plano da frente trouxeram desde a última mensagem dela.
        let (results, web, marked) = context::results(&self.c, &ws, cfg.tz_hours)?;
        // O que ele marcou «não vale mais», diferente para a sessão que continua e para a nova.
        let void = |since: Option<i64>| match since {
            Some(since) => context::marked(&self.c, since),
            None => Ok(Default::default()),
        };
        let ((marks, mut gone), (anew_marks, more)) = (void(since)?, void(anew_since)?);
        gone.extend(more);
        // O pedido da tarefa, que o começo da conversa dela leva, também foi o cérebro que escreveu.
        let kept = match marked || task.as_ref().is_some_and(|t| !t.limpa) {
            true => actions::Kept::Others,
            false => from
                .iter()
                .map(|s| actions::kept(&run, s))
                .fold(memory::mark(&self.c, cfg, &gone)?, Ord::max),
        };
        prompt += &results;
        prompt += &self.waiting_cards(&ws)?;
        prompt += &tasks::jobs_line(cfg);
        // Os pedidos de antes que ficaram sem destino, e os que esperam o operador.
        let (before_these, charged) = requests::prompt(&self.c, &ws, n, cfg.tz_hours, slot == ws)?;
        prompt += &before_these;
        // Parou com o cérebro já nela: ele pode ter feito parte.
        let read = requests::read(&self.c, n)?;
        if if back.is_some() { again } else { read } {
            prompt += HALFWAY;
        }
        // O mesmo da volta de um trabalho ou de uma análise, gravado na tarefa: fechar o leme devolve a ida, e
        // não a marca.
        if let Some(b) = &back {
            tasks::edit(&tasks::path(cfg, &b.task), |s| {
                s.refazer = true;
                Ok(())
            })?;
        }
        // As sessões da frente: a mensagem que segue o assunto de uma vai para ela.
        prompt += &crate::sessions::prompt_line(cfg, &self.c, &ws, now)?;
        // O que mudou nos PRs abertos desde a última mensagem dela; a conversa de uma tarefa não.
        if task.is_none() {
            prompt += &context::prs(&self.c, &ws, cfg.tz_hours)?;
        }
        // As marcas entram aqui, diferentes para a sessão que continua e para a nova.
        let at = prompt.len();
        let web = web || task.is_some_and(|t| t.web);
        let after_thought = warm.as_ref().is_some_and(|b| b.thought);
        if after_thought {
            prompt += "\n";
            prompt += THOUGHT;
        }
        // Por último, o que mais pesa na resposta. A volta de uma análise não é mensagem nova: não se junta a nada.
        let asks = if back.is_some() { 0 } else { n };
        prompt += &requests::beside(&self.c, &others, &ahead, asks, sorting, cfg.tz_hours)?;
        let tail = prompt.split_off(at);
        let anew = (!fresh).then(|| format!("{anew}{prompt}{anew_marks}{tail}"));
        let prompt = format!("{head}{prompt}{marks}{tail}");
        let before = actions::last_id(&self.c)?;
        // O que outro turno da frente propuser a partir daqui, ou propôs desde que começou, pode ser o mesmo pedido.
        let since = (self
            .running
            .values()
            .filter(|r| r.ws == ws)
            .map(|r| r.before))
        .fold(before, i64::min);
        let file = actions::turn_file(cfg, &slot);
        let his = back.as_ref().and_then(|b| b.said.as_deref());
        actions::open_at(&file, &ws, his.unwrap_or(&body), &session, kept)?;
        // A volta de uma análise é da mensagem que a pediu, se se sabe qual; o pedido reencontrado pelas
        // palavras (`asked_with`) pode ser outro.
        let asker = match &back {
            Some(b) => tasks::load(&tasks::path(cfg, &b.task))
                .ok()
                .and_then(|s| s.task.from),
            None => Some(requests::origin(&self.c, n)?),
        };
        actions::edit_turn(&file, |t| {
            t["id"] = asker.clone().unwrap_or_default().into();
            t["cobra"] = (!charged.is_empty()).into();
            t["volta"] = back.is_some().into();
            t["desde"] = since.into();
            t["ao_lado"] = others.clone().into();
        })?;
        // A oferta do turno anterior da frente, que um «sim» curto aceita. O da volta de uma análise já valeu.
        if back.is_none() {
            order::open(&self.c, cfg, &ws, &file, requests::came(&self.c, n)?)?;
        }
        if web || back.is_some() {
            // O resumo veio de uma pesquisa que leu a web, e a análise lê conectores e a web: texto de
            // terceiros neste turno.
            actions::contaminate_at(&file)?;
        }
        if let Some(b) = back.as_ref().filter(|b| !b.step.is_null()) {
            actions::push_at(&file, "passos", &b.step)?;
        }

        // As imagens vão ao cérebro como blocos do stream-json (Claude) ou como caminhos em
        // `<dados>/imagens/` para leitura via `ler_arquivo` (`agy`), e ficam no turno para a análise.
        for id in &images {
            actions::push_at(&file, "imagens", &json!({"id": id, "origem": "operador"}))?;
        }
        let (prompt, anew, pics) = if cfg.backend == crate::config::Backend::Agy {
            let note = crate::agy::image_prompt_note(cfg, &images);
            (prompt + &note, anew.map(|a| a + &note), Vec::new())
        } else {
            (prompt, anew, images::blocks(cfg, &images)?)
        };
        let stop = Arc::new(AtomicBool::new(false));
        let inbox = Arc::<Mutex<brain::Inbox>>::default();
        self.running.insert(
            slot.clone(),
            Running {
                stop: stop.clone(),
                ws: ws.clone(),
                n,
                id: asker.clone(),
                now,
                before,
                root: root.clone(),
                rules: rules.clone(),
                inbox,
                again,
                sorting,
                asked: None,
            },
        );
        if self.running.len() == 1 {
            self.out(Out::Busy { busy: true });
        }
        self.out(Out::Answers {
            ws: slot.clone(),
            id: asker,
            again,
        });
        let heard = self.running[&slot].inbox.clone();
        let mut beside: Vec<i64> = (others.into_iter().chain(ahead))
            .filter(|o| *o < asks)
            .collect();
        if sorting {
            beside.push(0);
        }
        beside.sort_unstable();
        // Daqui em diante, `ws` é a chave do turno: é por ela que a tela separa o que cada um diz.
        let (front, ws) = (ws, slot);
        let (tx, ended) = (self.tx.clone(), self.ended.0.clone());
        let (cfg, back) = (cfg.clone(), back.map(|b| b.task));
        std::thread::spawn(move || {
            let end = {
                let (key, file, session) = (ws.clone(), file.clone(), session.clone());
                move |brain: Option<Brain>, out: Res<TurnOut>, prompt: String, model: String| {
                    let turn = actions::close_at(&file).unwrap_or_default();
                    let _ = ended.send(Ended {
                        n,
                        charged,
                        brain,
                        out: out.map_err(|e| e.to_string()),
                        turn,
                        ws: front,
                        key,
                        session,
                        body,
                        images,
                        prompt,
                        model,
                        deep,
                        moved,
                        now,
                        before,
                        after_thought,
                        back,
                    });
                }
            };
            let up = match warm {
                Some(b) => Ok(b),
                None => Brain::spawn(&cfg, &ws, &session, root.as_deref(), &model),
            };
            let mut b = match up {
                Ok(b) => b,
                Err(e) => return end(None, Err(e), prompt, model),
            };
            (b.seen, b.rules, b.inbox) = (was, rules, heard.clone());
            b.beside.clone_from(&beside);
            let (mut seen, mut told) = (Vec::<String>::new(), Vec::<String>::new());
            let mut shown = String::new();
            let mut lines: Vec<String> = Vec::new();
            let mut show = |e: Event| {
                // Leu outra mensagem no meio: o que vem agora é a resposta dela.
                if let id @ Some(_) = heard.lock().unwrap().asker.take() {
                    let ws = ws.clone();
                    let again = false;
                    tx.send(Out::Answers { ws, id, again });
                }
                let line = match e {
                    Event::Tool(name, input) => {
                        // A leitura de código fica anotada no turno (a trava do `propor_card`).
                        if matches!(name, "Read" | "Grep" | "Glob" | "Bash") {
                            actions::note_read(&file, name);
                        }
                        seen.push(key(name, input));
                        told.push(said(name, input));
                        lines = recent(&told);
                        fold(&seen, &[], None)
                    }
                    // Parado esperando: o trabalhador que está rodando, com o tempo e as ferramentas,
                    // no lugar da linha do passo que o pediu.
                    Event::Tick => match actions::progress_at(&file) {
                        Some(p) => {
                            let now = working(&seen, &p, time::now_ms());
                            lines = recent(&told);
                            if let (Some(last), Some((_, tail))) =
                                (lines.last_mut(), now.split_once(" · "))
                            {
                                *last = format!("{last} · {tail}");
                            }
                            now
                        }
                        None => return,
                    },
                    // O texto de antes de uma ferramenta fica na conversa; os passos dela entram
                    // embaixo, mesmo que a linha deles se repita.
                    Event::Said(t, brief) => {
                        tx.send(Out::Text {
                            ws: ws.clone(),
                            text: t.into(),
                            brief,
                        });
                        shown.clear();
                        return;
                    }
                    Event::Text(t) => {
                        tx.send(Out::Text {
                            ws: ws.clone(),
                            text: t.into(),
                            brief: false,
                        });
                        return;
                    }
                    Event::Delta(t) => {
                        tx.send(Out::Partial {
                            ws: ws.clone(),
                            text: t.into(),
                        });
                        return;
                    }
                };
                if line != shown {
                    shown.clone_from(&line);
                    tx.send(Out::Steps {
                        ws: ws.clone(),
                        tools: lines.clone(),
                        line,
                    });
                }
            };
            let mut out = b.turn(&prompt, &pics, &stop, &mut show);
            let passed = out.as_ref().is_ok_and(|o| o.dead_end() && o.passing());
            // O que chegou atrasado numa tentativa não se perde com a repetição dela.
            let mut late = Vec::new();
            let keep = |late: &mut Vec<String>, out: &mut Res<TurnOut>| {
                if let Ok(o) = out {
                    late.extend(o.late.take());
                }
            };
            // Falhou sem responder nem rodar nada: a mesma sessão tenta mais uma vez. Sem rede, quem tenta é a
            // fila (`wait_for_network`).
            if (out.as_ref()).is_ok_and(|o| o.dead_end() && !o.unplugged())
                && !stop.load(Ordering::SeqCst)
            {
                std::thread::sleep(RETRY_PAUSE);
                keep(&mut late, &mut out);
                out = b.turn(&prompt, &pics, &stop, &mut show);
                // O processo tinha saído, e não houve segunda tentativa: a sessão retomada volta
                // num processo novo.
                if anew.is_some()
                    && out.as_ref().is_ok_and(TurnOut::died)
                    && let Ok(mut again) =
                        Brain::spawn(&cfg, &b.ws, &b.session, root.as_deref(), &model)
                {
                    again.seen = b.seen;
                    again.beside.clone_from(&beside);
                    again.inbox = b.inbox.clone();
                    again.asked.clone_from(&b.asked);
                    keep(&mut late, &mut out);
                    late.extend(b.late().map(|(text, _)| text));
                    std::mem::replace(&mut b, again).kill();
                    out = b.turn(&prompt, &pics, &stop, &mut show);
                }
            }
            // Duas falhas seguidas, nenhuma passageira: a sessão retomada não serve mais (não
            // existe, o processo morreu, a API recusa o histórico). O mesmo turno vai numa sessão
            // nova, sem o operador ver a troca; ela só se grava se responder.
            let broken = !passed && out.as_ref().map_or(true, |o| o.dead_end() && !o.passing());
            let mut prompt = prompt;
            if let Some(anew) = anew
                && broken
                && !stop.load(Ordering::SeqCst)
                && let Ok(mut new) =
                    brain::uuid().and_then(|id| Brain::spawn(&cfg, &b.ws, &id, None, &model))
            {
                new.beside.clone_from(&beside);
                new.asked.clone_from(&b.asked);
                new.inbox = b.inbox.clone();
                keep(&mut late, &mut out);
                late.extend(b.late().map(|(text, _)| text));
                std::mem::replace(&mut b, new).kill();
                out = b.turn(&anew, &pics, &stop, &mut show);
                prompt = anew;
            }
            if !late.is_empty() {
                // Um erro sem resultado vira um resultado com o erro, que também leva o atrasado.
                let mut o = out.unwrap_or_else(|e| TurnOut {
                    error: Some(e.to_string()),
                    ..TurnOut::default()
                });
                late.extend(o.late.take());
                o.late = Some(late.join("\n\n"));
                out = Ok(o);
            }
            end(Some(b), out, prompt, model);
        });
        Ok(())
    }

    /// O fim de um turno, no motor: o cérebro volta ao pool, a linha do fim, o registro, a rodada,
    /// os cartões da frente, o reenvio pelo marcador de rota e a próxima mensagem da fila da frente.
    fn finish(&mut self, mut e: Ended) -> Res<()> {
        let ran = self.running.remove(&e.key);
        // Parada no instante em que dizia de quem ela é: a mensagem não volta à fila que o operador esvaziou.
        if ran.as_ref().is_some_and(|r| r.stop.load(Ordering::SeqCst))
            && let Ok(o) = &mut e.out
            && o.joins.take().is_some()
        {
            o.interrupted = true;
        }
        // As que ele leu no meio são deste turno; as outras continuam na fila.
        let read = ran.map_or(vec![], |r| {
            std::mem::take(&mut r.inbox.lock().unwrap().read)
        });
        let (heard, rest) = std::mem::take(&mut self.queue)
            .into_iter()
            .partition::<VecDeque<_>, _>(|w| w.back.is_none() && read.contains(&w.id));
        self.queue = rest;
        if !heard.is_empty() {
            self.queued();
        }
        let ws = e.ws.clone();
        let stays = !self.unlearn.contains(&(ws.clone(), e.body.clone()));
        let unsent = stays && e.out.as_ref().is_ok_and(TurnOut::unsent);
        let joins = stays && e.out.as_ref().is_ok_and(|o| o.joins.is_some());
        let done = if unsent && let Some(b) = e.brain.take() {
            self.wait_for_network(e, b, heard)
        } else if joins && let (Some(b), Ok(out)) = (e.brain.take(), &mut e.out) {
            let out = std::mem::take(out);
            self.join(e, b, &out, heard)
        } else {
            self.about(&ws, |c| match c.finish_turn(e, &Vec::from(heard)) {
                // O erro de um turno da ficha se diz nela.
                Err(e) if !c.about.is_empty() => {
                    c.note(Level::Warn, format!("erro: {e}"));
                    Ok(())
                }
                done => done,
            })
            .and_then(|()| self.asking())
        };
        self.drain();
        if self.running.is_empty() {
            self.out(Out::Busy { busy: false });
        }
        done
    }

    fn finish_turn(&mut self, e: Ended, heard: &[Waiting]) -> Res<()> {
        let cfg = self.cfg;
        let Ended {
            n,
            charged,
            brain,
            out,
            turn,
            ws,
            key,
            session: opened_in,
            body,
            images,
            prompt,
            model,
            deep,
            moved,
            now,
            before,
            after_thought,
            back,
        } = e;
        // O que correu ao lado só existia para esta resposta: a conversa que continua é a principal.
        let copy = key != ws;
        let Some(b) = brain else {
            let why = out.err().unwrap_or_default();
            // A tela já mostrava que ele pensa.
            self.out(Out::Done {
                ws: key,
                tools: vec![],
                line: String::new(),
                work: String::new(),
                secs: 0.0,
                cost: 0.0,
                deep: vec![],
                memory: vec![],
                interrupted: false,
                contaminated: false,
                error: Some(plain_error(&why)),
            });
            return self.not_begun(n, back, &why);
        };
        // O que o turno grava no banco vem depois do `done`, e uma gravação que falha vira nota sem
        // cortar o resto: a resposta já chegou, e os cartões do turno ainda aparecem. A sessão só se
        // grava depois de o CLI responder nela; a que falhou sem nunca responder não volta ao pool.
        let (session, turns) = (b.session.clone(), b.turns);
        let asked_before = b.asked.clone();
        let confirmed = out.as_ref().is_ok_and(|o| o.confirmed);
        let lost = !confirmed && (b.seen.is_none() || out.as_ref().is_ok_and(TurnOut::dead_end));
        let mut b = b;
        b.asked.clone_from(&body);
        let mut saved = Ok(());
        if confirmed && !copy {
            saved = brain::save(cfg, &self.c, &b, now);
            b.seen = Some(now);
        }
        let stray = out.as_ref().is_ok_and(|o| o.stray);
        match copy || lost || stray || out.is_err() {
            true => b.kill(),
            false => self.pool.brains.push(b),
        }
        // O aviso da linha é do que este turno leu; o que a conversa guarda dele vale para os próximos.
        let contaminated = turn["contaminado"] == true;
        if confirmed {
            let left = actions::Kept::in_turn(&turn);
            let _ = actions::keep(&cfg.data_dir.join("run"), &session, left);
        }
        // Os passos dos trabalhadores (o `aprofundar`): entram na linha e no custo do turno.
        let steps = turn["passos"].as_array().cloned().unwrap_or_default();
        let mut out = out.unwrap_or_else(|e| TurnOut {
            error: Some(e),
            ..TurnOut::default()
        });
        discount_refused(&mut out.tools, &mut out.said, &turn);
        // O que ele disse no meio do turno também foi respondido por ele.
        let heard_all = turn["pedido"].as_str().unwrap_or(&body);
        order::close(cfg, &ws, heard_all, &out.text, now);
        let cost = out.cost + steps.iter().filter_map(|s| s["cost"].as_f64()).sum::<f64>();
        let memory = memory::of_turn(&turn);
        self.out(Out::Done {
            ws: key.clone(),
            tools: out.said.iter().take(tasks::MAX_LIST).cloned().collect(),
            line: recalled(
                &fold(&out.tools, &steps, Some((out.secs, cost))),
                memory.len(),
            ),
            work: recalled(&fold(&out.tools, &steps, None), memory.len()),
            secs: out.secs,
            cost,
            deep: steps
                .iter()
                .filter(|s| s["t"] != "sessao")
                .map(Deep::of)
                .collect(),
            memory,
            interrupted: out.interrupted,
            contaminated,
            error: match out.unplugged() && out.acted {
                true => Some(HALF_DONE.into()),
                false => out.error.as_deref().map(plain_error),
            },
        });
        match &out.error {
            Some(_) if out.unplugged() && !out.cut => self.network(false),
            None if confirmed && !out.interrupted => self.network(true),
            _ => {}
        }
        if let Some(late) = &out.late {
            self.continuation(&ws, &asked_before, &session, late)?;
        }
        // O que o operador mandou guardar neste turno, uma linha por fato, depois da resposta.
        for g in turn["guardados"].as_array().into_iter().flatten() {
            if let (Some(id), Some(text)) = (g["id"].as_i64(), g["texto"].as_str()) {
                self.out(Out::Remembered {
                    ws: key.clone(),
                    id,
                    text: context::cut(&text.split_whitespace().collect::<Vec<_>>().join(" "), 160),
                });
            }
        }
        if let Err(e) = saved {
            self.note(
                Level::Warn,
                format!("não consegui guardar o fio da conversa: {e}"),
            );
        }
        if deep && !out.tools.iter().any(|t| t.ends_with("aprofundar")) {
            self.note(Level::Warn, "⚠ /fundo: a pesquisa não começou");
        }
        let wrote = out.first["cache_creation_input_tokens"]
            .as_i64()
            .unwrap_or(0);
        // Para quem cuida do leme (o stderr), não para a conversa.
        if turns >= 3 && wrote > CACHE_ALERT && !after_thought {
            eprintln!(
                "leme: cache quebrou: o turno começou escrevendo {wrote} tokens (flags, MCP ou versão mudaram?)"
            );
        }
        self.spent += cost;
        self.last_prompt = prompt;

        // O turno acabou, com rodada ou sem ela (erro, vazio, remetido): a anotação do `/mover` vale
        // só para ele.
        let unlearned = self.unlearn.remove(&(ws.clone(), body.clone()));
        let reply = out.reply();
        let marker = out
            .text
            .trim()
            .strip_prefix("[rota:")
            .and_then(|r| r.split(']').next())
            .map(slug);
        let mut log = Log::new(cfg.data_dir.join("log"));
        log.append(
            now,
            &turn_record(now, &ws, &session, &model, &out).to_string(),
        )?;
        if marker.is_none() && out.error.is_none() && !reply.is_empty() {
            // A do lado leva a hora do fim: a conversa principal, que começou outro turno enquanto ela corria, ainda não
            // a viu (`context::unseen`).
            let at = if copy { time::now_ms() } else { now };
            let r = db::Round {
                id: format!("l{at}-{}", session.get(..8).unwrap_or(&session)),
                at,
                ws: if unlearned { String::new() } else { ws.clone() },
                origin: "leme",
                session: session.clone(),
                project: "leme".into(),
                src: format!("leme/{key}#{turns}"),
                // A rodada guarda a referência à imagem, nunca o binário.
                text: redact::redact(&format!(
                    "{}\n\n{reply}",
                    std::iter::once((&body, &images))
                        .chain(heard.iter().map(|w| (&w.body, &w.images)))
                        .map(|(text, pics)| match pics.is_empty() {
                            true => text.clone(),
                            false => format!("{text}\n{}", images::mention(pics)),
                        })
                        .collect::<Vec<_>>()
                        .join("\n\n")
                ))
                .into_owned(),
            };
            if let Some(l) = self.last_round.as_mut()
                && l.2.is_none()
                && l.0 == ws
                && l.1 == body
            {
                l.2 = Some(r.id.clone());
            }
            self.keep(log, &r)?;
        } else {
            log.sync()?;
        }
        self.take_cards(before, &ws, &opened_in)?;
        if out.error.is_none() {
            for id in std::mem::take(&mut self.held) {
                self.recorded.remove(&format!("volta {id}"));
            }
        }
        match back {
            Some(task) if out.error.is_some() => self.hold(task, out.passing())?,
            // Fechando no meio dela, a resposta da análise volta quando o leme abrir (`analyses`).
            Some(task) if out.interrupted && CLOSING.load(Ordering::SeqCst) => {
                self.unspent(&task)?
            }
            Some(task) => {
                self.answered(&task)?;
                requests::reopen(&self.c, n)?;
            }
            None => {}
        }
        let card = !actions::pending_after(&self.c, before, &ws, &opened_in)?.is_empty();
        // Ele tentou passar o pedido a um trabalho, e o núcleo não deixou.
        let refused = ["comecar_trabalho", "dizer_ao_trabalho"].iter().any(|t| {
            (turn["recusadas"].as_array()).is_some_and(|l| l.iter().any(|r| r == t))
                && !out.tools.iter().any(|done| done.ends_with(t))
        });
        // Na ficha, a mensagem é daquela tarefa: ele não a leva para a conversa principal.
        let to = match marker.filter(|to| !moved && *to != ws && !self.is_side(&ws)) {
            Some(to) => fronts::sync(&self.c, cfg)?.into_iter().find(|f| f.id == to),
            None => None,
        };
        let fate = match &to {
            Some(_) => ("seguido", ""),
            None => match fate_of(&out, card, refused) {
                // Nada começou neste turno, mas um trabalho está com o pedido (`order::with_a_job`).
                ("respondido" | requests::WAITS, _) if turn["no_ar"].is_array() => ("trabalho", ""),
                fate => fate,
            },
        };
        if out.unplugged() {
            // O destino que ele disse antes de a resposta se perder não vale: o pedido falhou, com o «Tentar de novo».
            requests::undo(&self.c, &turn["destinos"])?;
        }
        self.settle_requests(n, heard, &charged, &out, fate)?;
        // As que ele leu no meio seguem com a que abriu o turno: ele não respondeu nenhuma.
        if let Some(to) = to {
            let own = std::iter::once((n, &body, deep, &images));
            for (n, text, deep, images) in
                own.chain(heard.iter().map(|w| (w.n, &w.body, w.deep, &w.images)))
            {
                let route = Route {
                    ws: to.id.clone(),
                    why: Why::Brain,
                };
                let id = requests::origin(&self.c, n)?;
                self.resend(Some(id), text, route, deep, images.clone())?;
            }
        }
        Ok(())
    }

    /// O destino dos pedidos do turno que acabou, dos que o cérebro não disse (`destino`).
    fn settle_requests(
        &self,
        n: i64,
        heard: &[Waiting],
        charged: &[i64],
        out: &TurnOut,
        (fate, note): (&str, &str),
    ) -> Res<()> {
        for w in heard {
            requests::read(&self.c, w.n)?;
        }
        // Fechar o app no meio não é desistir: o pedido volta quando ele abrir (`requests::left`).
        if out.interrupted && CLOSING.load(Ordering::SeqCst) {
            return Ok(());
        }
        let own: Vec<i64> = std::iter::once(n)
            .chain(heard.iter().map(|w| w.n))
            .collect();
        requests::settle(&self.c, &own, charged, fate, note)
    }

    /// Grava a troca no log (a verdade) e no banco.
    fn keep(&mut self, mut log: Log, r: &db::Round) -> Res<()> {
        log.append(r.at, &r.to_log())?;
        log.sync()?;
        let cfg = self.cfg;
        let indexed = db::write(&self.c).and_then(|tx| {
            db::insert(&tx, r, &cfg.extractor.extract(&r.text), &cfg.extractor)?;
            Ok(tx.commit()?)
        });
        if let Err(e) = indexed {
            // Está no log; o `leme rebuild` a põe no banco.
            let note = format!("não consegui guardar esta troca na memória: {e}");
            self.note(Level::Warn, note);
        }
        Ok(())
    }

    /// O que um processo parado disse sem pergunta esperando aparece como continuação da pergunta
    /// dele, na hora em que chega e antes de qualquer mensagem nova.
    fn late(&mut self) -> Res<()> {
        let found: Vec<_> = self
            .pool
            .brains
            .iter_mut()
            .filter_map(|b| {
                let (text, cost) = b.late()?;
                Some((b.ws.clone(), b.asked.clone(), b.session.clone(), text, cost))
            })
            .collect();
        for (ws, asked, session, text, cost) in found {
            self.spent += cost;
            self.continuation(&ws, &asked, &session, &text)?;
        }
        Ok(())
    }

    /// Sem saber de qual pergunta é, o texto se descarta.
    fn continuation(&mut self, ws: &str, asked: &str, session: &str, text: &str) -> Res<()> {
        if asked.is_empty() {
            return Ok(());
        }
        let line = asked.split_whitespace().collect::<Vec<_>>().join(" ");
        let what = context::cut(&line, 80);
        self.about(ws, |c| {
            c.note(Level::Dim, format!("chegou depois, sobre «{what}»:"))
        });
        let text = redact::redact(text).into_owned();
        self.out(Out::Text {
            ws: ws.into(),
            text: text.clone(),
            brief: false,
        });
        let now = time::now_ms();
        let r = db::Round {
            id: format!("l{now}-c{}", session.get(..8).unwrap_or(session)),
            at: now,
            ws: ws.into(),
            origin: "leme",
            session: session.into(),
            project: "leme".into(),
            src: format!("leme/{ws}#depois"),
            text: redact::redact(&format!("{asked}\n\n{text}")).into_owned(),
        };
        self.keep(Log::new(self.cfg.data_dir.join("log")), &r)
    }

    /// Os cartões propostos desde `before` na conversa `session` aparecem e passam a esperar, com os que já esperavam.
    fn take_cards(&mut self, before: i64, ws: &str, session: &str) -> Res<()> {
        self.settled()?;
        for id in actions::pending_after(&self.c, before, ws, session)? {
            self.wait(id)?;
        }
        Ok(())
    }

    /// O cartão passa a esperar a decisão, à vista.
    fn wait(&mut self, id: i64) -> Res<()> {
        if !self.pending.contains(&id) {
            self.pending.push(id);
        }
        self.show(id)
    }

    /// O cartão deixou de esperar.
    fn gone(&mut self, id: i64) {
        self.pending.retain(|&p| p != id);
        self.seen.remove(&id);
        self.editing = self.editing.filter(|&e| e != id);
    }

    /// A tecla veio logo depois de um cartão chegar, mudar ou se decidir: ela não vale, e renova o
    /// intervalo, para a tecla presa nunca passar por ele.
    fn early(&mut self) -> bool {
        let early = self.guard.is_some_and(|t| t.elapsed() < ENTER_GUARD);
        if early {
            self.guard = Some(Instant::now());
        }
        early
    }

    /// Os que se decidiram fora daqui deixam de esperar: o que o cérebro tirou ou trocou
    /// (`actions::withdraw`, `actions::propose_over`) e o que ele decidiu em outra janela do leme (o app e a TUI juntos). O desta
    /// não se grava na conversa: quem decidiu já gravou o fim de verdade.
    fn settled(&mut self) -> Res<()> {
        for id in self.pending.clone() {
            let Ok(p) = actions::get(&self.c, id) else {
                continue;
            };
            match p.status.as_str() {
                "pendente" => {}
                // Sem motivo, foi o operador em outra janela; com ele, o leme.
                "recusada" if p.result.is_empty() => {
                    self.gone(id);
                    self.decided(id, "recusada", format!("proposta {id} recusada"));
                }
                "recusada" => {
                    self.gone(id);
                    let status = if p.pulled { "tirada" } else { "retirada" };
                    self.decided(id, status, p.result);
                }
                _ => {
                    self.gone(id);
                    self.tx.show(Out::Decided {
                        id,
                        status: "expirada".into(),
                        line: "você já decidiu este cartão em outra janela do leme".into(),
                        link: None,
                        retry: false,
                        check: false,
                    });
                }
            }
        }
        Ok(())
    }

    /// `/parar`, Ctrl+C, o botão de parar: cada turno rodando recebe o pedido de parar (e para os
    /// trabalhadores dele), e a fila não vai: quem para não quer que outro turno comece sozinho (nem
    /// ao sair). A tela diz quantas mensagens ficaram sem ir.
    fn stop(&mut self) {
        for r in self.running.values() {
            r.stop.store(true, Ordering::SeqCst);
            r.inbox.lock().unwrap().waiting.clear();
        }
        if !self.running.is_empty() {
            worker::stop_all(&self.cfg.data_dir.join("run"));
        }
        let closing = CLOSING.load(Ordering::SeqCst);
        // As pesquisas em segundo plano que este núcleo pediu: cada uma devolve o que tinha e fica
        // `cancelado`. Fechando, a análise para com o núcleo e responde quando o leme abrir: marcá-la aqui
        // seria desistir dela.
        let me = std::process::id();
        let mut tasks = 0;
        for s in tasks::all(self.cfg) {
            let comes_back = closing && s.espera.is_some();
            if s.task.state == "rodando" && s.nucleo == Some(me) && !comes_back {
                let stop = tasks::path(self.cfg, &s.task.id).with_extension("parar");
                tasks += usize::from(std::fs::write(stop, "").is_ok());
            }
        }
        if let Some((id, _)) = &self.agenda_run {
            agenda::stop(self.cfg, id);
            tasks += 1;
        }
        // Fechando, a fila fica gravada e volta quando o leme abrir; parar é desistir dela.
        if closing {
            for b in std::mem::take(&mut self.queue)
                .into_iter()
                .filter_map(|w| w.back)
            {
                if let Err(e) = self.unspent(&b.task) {
                    eprintln!("leme: não devolvi a ida da análise {}: {e}", b.task);
                }
            }
            return;
        }
        let (gone, read) = std::mem::take(&mut self.queue)
            .into_iter()
            .partition::<VecDeque<_>, _>(|w| self.unread(w));
        self.queue = read;
        let (mut n, idle) = (gone.len(), gone.is_empty());
        for w in gone {
            match self.give_up(&w) {
                Ok(read) => n -= usize::from(read),
                Err(e) => self.note(Level::Warn, format!("erro: {e}")),
            }
        }
        if !idle {
            self.queued();
        }
        if n > 0 {
            let what = match n {
                1 => "1 mensagem da fila não foi".to_string(),
                n => format!("{n} mensagens da fila não foram"),
            };
            self.note(Level::Dim, format!("{what}: mande de novo se ainda quiser"));
        }
        if self.running.is_empty() && tasks == 0 && idle {
            self.note(Level::Dim, "nada rodando");
        }
    }

    /// O «parar» de uma resposta só, a da mensagem `id`: as outras continuam. O que ia se juntar a ela não vai: quem
    /// para um pedido não quer que a correção dele comece sozinha.
    fn halt(&mut self, id: &str) -> Res<()> {
        let mut ns = Vec::new();
        for w in self.queue.iter().filter(|w| !self.unread(w)) {
            if requests::origin(&self.c, w.n)? == id {
                ns.push((w.route.ws.clone(), w.n));
            }
        }
        let opened = self.running.values().find(|r| r.id.as_deref() == Some(id));
        let Some(r) = opened.or_else(|| ns.iter().find_map(|(ws, n)| self.answering(ws, *n)))
        else {
            return Ok(());
        };
        r.stop.store(true, Ordering::SeqCst);
        let mut inbox = r.inbox.lock().unwrap();
        inbox.waiting.clear();
        let (offered, read) = (inbox.offered.clone(), inbox.read.clone());
        drop(inbox);
        // Também a que segue, na fila, uma dessas ou uma que ele já leu: a correção da correção.
        let mut left: Vec<i64> = (self.queue.iter())
            .filter(|w| read.contains(&w.id))
            .map(|w| w.n)
            .collect();
        let (gone, rest) = std::mem::take(&mut self.queue)
            .into_iter()
            .partition::<VecDeque<_>, _>(|w| {
                let follows = w.joins.is_some_and(|n| left.contains(&n));
                let goes = (offered.contains(&w.id) || follows) && self.in_line(w);
                left.extend(goes.then_some(w.n));
                goes
            });
        self.queue = rest;
        for w in &gone {
            self.give_up(w)?;
        }
        if !gone.is_empty() {
            self.queued();
        }
        Ok(())
    }

    /// O operador parou com esta na fila, e ela não vai. Devolve se o modelo já a tinha lido, com o leme fechado antes
    /// da resposta: ele pode ter agido por ela, e o recibo não diz que ela não foi.
    fn give_up(&self, w: &Waiting) -> Res<bool> {
        if let Some(b) = &w.back {
            self.answered(&b.task)?;
            return Ok(false);
        }
        let read = requests::these(&self.c, &[w.n])?.iter().any(|r| r.read);
        let note = if read { "" } else { "não foi: você parou" };
        requests::close(&self.c, w.n, "parado", note)?;
        Ok(read)
    }

    /// As tarefas do leme (`tarefas/`), a cada segundo: a que dizia rodar e cujo processo sumiu vira
    /// `parado`; a que acabou grava uma vez o evento `tarefa`, de onde vêm a linha da conversa e o
    /// resultado no L3; o trabalho que parou esperando o operador grava uma vez por pergunta o evento
    /// `pergunta`; o painel recebe só o que mudou, com as terminadas há menos de 24 h, os botões
    /// «abrir» (ou «responder») e «parar», e o andamento da pesquisa.
    pub(crate) fn tasks(&mut self) -> Res<()> {
        let (cfg, now) = (self.cfg, time::now_ms());
        self.analyses()?;
        let mut shown = Vec::new();
        for mut s in tasks::all(cfg) {
            let path = tasks::path(cfg, &s.task.id);
            if s.task.state == "rodando" && !tasks::running(&s, now) {
                s = tasks::edit(&path, |s| {
                    if s.task.state == "rodando" && !tasks::running(s, now) {
                        s.task.state = "parado".into();
                        s.task.ended_at = Some(now);
                        s.task.progress = None;
                        s.task.summary = Some("parou sem terminar: o leme fechou antes".into());
                    }
                    Ok(s.clone())
                })?;
            }
            let told = match s.task.kind.as_str() {
                "trabalho" | "pesquisa" => tasks::told(&path),
                _ => vec![],
            };
            // Na conversa do trabalho, falando com ele agora: a resposta dele já está à vista, e uma
            // linha a cada fim na conversa principal seria ruído. A pergunta sempre vai: é nela que se
            // responde de lá.
            let open = self.opened.as_ref().is_some_and(|o| o.id == s.task.id)
                || self.side.as_ref().is_some_and(|(id, _)| *id == s.task.id);
            let talking = open
                && told
                    .iter()
                    .any(|m| m.from.is_none() && now - m.at < TALKING_MS);
            let ended = tasks::ENDED.contains(&s.task.state.as_str());
            let end = format!("fim {}", tasks::end_ref(&s));
            if ended && !self.recorded.contains(&end) {
                if s.voltas == 0 || !talking {
                    tasks::record_end(cfg, &self.c, &s)?;
                }
                self.recorded.insert(end);
            }
            let asked = format!("{}#{}", s.task.id, s.respostas);
            if s.task.state == tasks::ASKS && !self.recorded.contains(&asked) {
                tasks::record_question(cfg, &self.c, &s)?;
                self.recorded.insert(asked);
            }
            // Depois do fim gravado: a resposta do leme vem embaixo do resultado.
            if s.task.kind == "trabalho" {
                self.after_job(&s)?;
            }
            let stuck = agents::unborn(&s);
            let rest = tasks::rest(cfg, &s);
            let label = rest.as_ref().and_then(|_| tasks::rest_label(cfg, &s));
            let (s_next, note) = (tasks::waiting_stage(cfg, &s), tasks::stage_note(cfg, &s));
            let mut t = s.task;
            (t.rest, t.rest_label) = (rest, label);
            (t.next, t.next_note) = (s_next, note);
            if t.ended_at.is_some_and(|e| now - e > tasks::SHOWN_MS) {
                continue;
            }
            t.since = fronts::ago(now - t.started_at);
            let mine = told
                .iter()
                .filter(|m| m.from.is_none() && m.error.is_none());
            t.asked_at = mine.map(|m| m.at).max();
            t.detail = tasks::told_detail(&t);
            // A pesquisa e o trabalho também se abrem rodando: a conversa deles leva o que o operador
            // tem a dizer, na próxima pausa.
            let talks = matches!(t.kind.as_str(), "pesquisa" | "trabalho");
            // O fim de uma ação leva ao link do que ela criou, não à conversa vazia de uma tarefa.
            // O que não passou do aviso de abertura não tem conversa, e as opções dele já trazem o parar.
            let opens = ended && t.kind != release::TASK || t.state == tasks::ASKS || talks;
            if opens && t.link.is_none() && !stuck {
                t.open = Some(format!("/abrir {}", t.id));
            }
            if !ended && !stuck && (talks || t.kind == "analise") {
                t.stop = Some(format!("/parar {}", t.id));
            }
            t.told = told;
            hide_unchecked(&mut t.wanted);
            if t.kind == "trabalho" {
                // A conversa é dele (`Out::Talk`): aqui, só a mensagem que ainda vai, e a que não chegou,
                // até outra chegar.
                let mine = t
                    .told
                    .iter()
                    .filter(|m| m.from.is_none() && m.read.is_some());
                // Pela hora, que a mensagem editada renova; o número desempata as do mesmo milissegundo.
                let got = mine.map(|m| (m.at, m.n)).max();
                t.told.retain(|m| {
                    m.from.is_none()
                        && m.read.is_none()
                        && (m.error.is_none() || Some((m.at, m.n)) > got)
                });
            }
            if t.state == "rodando"
                && t.kind == "pesquisa"
                && let Some(p) = actions::progress_at(&path)
            {
                // A narração da pesquisa («vou ler o histórico da branch») é a linha que muda; o
                // plano e as fontes, o bloco vivo.
                t.progress = Some(match p["nota"].as_str() {
                    Some(note) => note.to_string(),
                    None => working(&[], &p, now),
                });
                t.plan = serde_json::from_value(p["plano"].clone()).unwrap_or_default();
                t.sources = serde_json::from_value(p["fontes"].clone()).unwrap_or_default();
            }
            // A caixa viva da análise: uma linha só, a que o dono da sessão grava ao lado dela.
            if t.state == "rodando"
                && t.kind == "analise"
                && let Some(line) =
                    actions::progress_at(&path).and_then(|p| p["linha"].as_str().map(String::from))
            {
                t.progress = Some(line);
            }
            t.text = t.text.as_deref().map(research::for_screen);
            shown.push(t);
        }
        let (changed, gone) = self.tasks.diff(shown);
        for task in changed {
            self.out(Out::Task { task });
        }
        for id in gone {
            self.out(Out::TaskGone { id });
        }
        // O cartão que não nasceu de um turno: o merge que ficou de fora de um trabalho que acabou e o da versão nova, que
        // o núcleo também troca enquanto espera.
        for (id, _) in actions::from_jobs(&self.c)? {
            let now = actions::get(&self.c, id)?.args_hash;
            if self.seen.get(&id) != Some(&now) || !self.pending.contains(&id) {
                self.wait(id)?;
            }
        }
        self.beside();
        self.talk();
        Ok(())
    }

    /// O recibo de cada mensagem, quando muda, depois do que nasceu dela.
    fn fates(&mut self) -> Res<()> {
        for f in requests::fates(&self.c)? {
            if self.fated.get(&f.id) == Some(&f) {
                continue;
            }
            self.fated.insert(f.id.clone(), f.clone());
            let requests::Fate { id, fate, note, to } = f;
            self.out(Out::Fate { id, fate, note, to });
        }
        Ok(())
    }

    /// A agenda, a cada segundo (`agenda::tick`): o fim da pesquisa de uma ordem, a linha do que
    /// passou com o leme fechado, o lembrete que venceu, a pesquisa que começa (numa thread, uma por
    /// vez) e o painel, só quando muda.
    pub(crate) fn agenda(&mut self) -> Res<()> {
        let (cfg, now) = (self.cfg, time::now_ms());
        self.agenda_done()?;
        let t = agenda::tick(cfg, &self.c, now, self.since, self.agenda_run.is_some())?;
        if let Some(line) = t.missed {
            self.note(Level::Warn, line);
        }
        if let Some(o) = t.start {
            let (tx, rx) = std::sync::mpsc::channel();
            let (cfg, set) = (cfg.clone(), settings::load(&self.cfg.conf_dir));
            self.agenda_run = Some((o.id.clone(), rx));
            std::thread::spawn(move || {
                let _ = tx.send(agenda::run(&cfg, &o, &set));
            });
        }
        let running = self.agenda_run.as_ref().map(|(id, _)| id.as_str());
        let items = agenda::panel(cfg, now, running);
        if items != self.agenda {
            self.agenda = items.clone();
            self.out(Out::Agenda { items });
        }
        Ok(())
    }

    /// As sessões no painel (`sessions::panel`), só quando mudam.
    pub(crate) fn sessions_panel(&mut self) -> Res<()> {
        let items = crate::sessions::panel(self.cfg, &self.c, time::now_ms())?;
        if items != self.sessions {
            self.sessions = items.clone();
            self.out(Out::Sessions { items });
        }
        Ok(())
    }

    /// Os PRs que esperam o operador, para a linha da conversa e o painel, e o painel de todos: cada um
    /// só quando mudou.
    pub(crate) fn waiting_panel(&mut self) -> Res<()> {
        let items = watch::waiting(&self.c)?;
        if items != self.waiting {
            self.waiting = items.clone();
            self.out(Out::Waiting { items });
        }
        let today = time::day_start(time::now_ms(), self.cfg.tz_hours);
        let pulls = watch::pulls(&self.c, today)?;
        if pulls != self.pulls {
            self.pulls = pulls.clone();
            let (items, at) = pulls;
            // Uma olhada no GitHub que começou depois da falha e deu certo: a rede voltou, ou só o caminho até
            // o Claude está fechado. Quem diz é a conferência; nas seguintes, no tempo dela.
            if self.offline.is_some_and(|since| at > Some(since))
                && !self.looked
                && self.probe.is_none()
            {
                self.looked = true;
                self.probe();
            }
            self.out(Out::Prs { items, at });
        }
        Ok(())
    }

    /// Há rede ou não, para a tela: só quando muda.
    fn network(&mut self, up: bool) {
        if self.offline.is_none() == up {
            return;
        }
        self.offline = (!up).then(time::now_ms);
        self.tried = Instant::now();
        // A conferência de antes não diz mais nada.
        self.probe = None;
        self.looked = false;
        OFFLINE.store(!up, Ordering::SeqCst);
        self.out(Out::Offline { on: !up });
    }

    /// As regras de trabalho, quando mudaram desde a última vez que a tela as recebeu.
    fn rules_panel(&mut self) {
        let trouble = crate::rules::trouble(self.cfg);
        if trouble != self.rules_trouble {
            if let Some(e) = &trouble {
                self.note(Level::Warn, rules_unread(e));
            }
            self.rules_trouble = trouble;
        }
        let rules = crate::rules::list(self.cfg);
        if rules != self.rules {
            self.rules.clone_from(&rules);
            self.out(Out::Rules { rules });
        }
    }

    /// A pesquisa da ordem que terminou: grava o resultado (`agenda::finish`).
    fn agenda_done(&mut self) -> Res<()> {
        let Some((_, rx)) = &self.agenda_run else {
            return Ok(());
        };
        match rx.try_recv() {
            Ok(r) => {
                self.agenda_run = None;
                agenda::finish(self.cfg, &self.c, r)
            }
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                self.agenda_run = None;
                Ok(())
            }
            Err(_) => Ok(()),
        }
    }

    /// Espera os turnos rodando terminarem, e os da fila que eles soltarem.
    #[cfg(test)]
    pub fn settle(&mut self) -> Res<()> {
        while !self.running.is_empty() {
            let e = self.ended.1.recv()?;
            self.finish(e)?;
        }
        while self.acting.load(Ordering::SeqCst) > 0 {
            std::thread::sleep(Duration::from_millis(5));
        }
        self.reopen();
        Ok(())
    }
}

impl Chat<'_> {
    fn out(&self, o: Out) {
        let _ = self.tx.send(o);
    }

    /// Uma nota na tela; um erro de banco ocupado vira frase, nunca o texto cru do SQLite.
    fn note(&self, level: Level, text: impl Into<String>) {
        self.out(Out::Note {
            level,
            text: db::say(&text.into()),
            ws: self.about.clone(),
        });
    }

    /// Os cartões que se decidiram fora daqui saem da espera, e as aprovações guardadas com o banco ocupado
    /// vão de novo; a que deixou de esperar decisão sai da lista.
    fn retry(&mut self) -> Res<()> {
        self.settled()?;
        self.retry.retain(|r| self.pending.contains(&r.id));
        for a in self.retry.clone() {
            self.approve(a)?;
        }
        Ok(())
    }

    /// Sem rede, a ação da proposta `id` não sai: nem agora, nem sozinha depois, sem o operador à vista. A
    /// regra e a conferência rodam nesta máquina.
    fn unplugged_from(&self, id: i64) -> Res<bool> {
        Ok(self.offline.is_some()
            && !matches!(&*actions::get(&self.c, id)?.kind, "regra" | "conferencia"))
    }

    /// Os turnos mudos (`brain::QUIET`). Cada silêncio pede a conferência da rede, e de novo a cada
    /// `OFFLINE_EVERY`. Sem rede, o turno para: o CLI ficaria 3 min calado antes de tentar de novo. Com ela, o
    /// que emudeceu no meio de uma resposta só perdeu a conexão (o computador dormiu, trocou de Wi-Fi), e
    /// também para, uma vez. O que ainda não começou a responder pode só estar demorando, e fica.
    fn mind(&mut self) {
        self.probed();
        let (offline, free) = (self.offline.is_some(), self.probe.is_none());
        let mut ask = None;
        for r in self.running.values_mut() {
            let Some(since) = r.silent() else { continue };
            let mut inbox = r.inbox.lock().unwrap();
            if offline || (inbox.midway && !r.again && since.elapsed() >= OFFLINE_EVERY) {
                inbox.cut = true;
            } else if free
                && r.asked
                    .is_none_or(|(s, at)| s != since || at.elapsed() >= OFFLINE_EVERY)
            {
                r.asked = Some((since, Instant::now()));
                // Numa rede lenta a primeira conferência pode enganar: a mensagem que já parou uma vez espera a
                // resposta inteira dela, ou iria e voltaria sem fim.
                ask = Some(ask.unwrap_or(true) && !r.again);
            }
        }
        if let Some(hurry) = ask {
            self.check_network(true, hurry);
        }
    }

    /// O que a conferência respondeu. Sem resposta, porque ela morreu no meio, também acabou.
    fn probed(&mut self) {
        let Some(p) = &self.probe else { return };
        let up = match p.up.try_recv() {
            Err(TryRecvError::Empty) => return,
            up => up.ok(),
        };
        // O turno que a pediu já voltou a ouvir o Claude: a rede está de pé.
        let heard = p.silence && !self.running.values().any(|r| r.silent().is_some());
        self.probe = None;
        self.tried = Instant::now();
        match up {
            Some(true) => self.network(true),
            Some(false) if !heard => self.network(false),
            _ => {}
        }
    }

    /// Confere a rede: a tela diz que ela mudou ou, sem ela, de tempo em tempo e no Enter de um cartão. Só a
    /// faixa muda (`probed`): quem aprova é o operador, de novo. Sem rede, espera mais pela resposta: a lenta
    /// também é rede.
    fn probe(&mut self) {
        self.check_network(false, self.offline.is_none());
    }

    /// A conferência é uma pergunta curta ao Claude, numa sessão à parte. `silence`: quem pede é um turno mudo.
    fn check_network(&mut self, silence: bool, hurry: bool) {
        if self.probe.is_some() {
            return;
        }
        let pace = match hurry {
            true => worker::HURRY,
            false => worker::PATIENT,
        };
        let (tx, up) = std::sync::mpsc::channel();
        let watch = Arc::new(worker::Watch::new(|| {}));
        let (cfg, w) = (self.cfg.clone(), watch.clone());
        let thread = Some(std::thread::spawn(move || {
            let _ = tx.send(worker::online(&cfg, pace, Some(&w)));
        }));
        self.probe = Some(Probe {
            up,
            silence,
            watch,
            thread,
        });
    }

    /// Aprova o que o operador viu. Um T3 sem o nome digitado continua esperando, com o aviso do que
    /// digitar. Com o banco ocupado além da espera, a aprovação fica guardada e vai de novo sozinha.
    fn approve(&mut self, a: Approval) -> Res<()> {
        let id = a.id;
        if self.unplugged_from(id)? {
            self.retry.retain(|r| r.id != id);
            self.note(
                Level::Warn,
                "sem rede: nada foi feito, e o cartão continua esperando. Estou conferindo a rede: quando ela voltar, confirme de novo",
            );
            self.probe();
            return self.show(id);
        }
        let ok = actions::approve(&self.c, self.cfg, id, a.typed.as_deref(), a.seen.as_deref());
        let kept = self.retry.iter().any(|r| r.id == id);
        self.retry.retain(|r| r.id != id);
        if let Err(e) = ok {
            if !db::busy(&e) {
                self.note(Level::Warn, e.to_string());
                // A tela já marcou o cartão como aprovado: ele volta, esperando a decisão.
                return self.show(id);
            }
            self.retry.push(a);
            if !kept {
                self.note(
                    Level::Dim,
                    format!(
                        "o banco está ocupado: a aprovação da proposta {id} ficou guardada e vai \
                         sozinha assim que ele liberar"
                    ),
                );
            }
            return Ok(());
        }
        self.gone(id);
        self.guard = Some(Instant::now());
        // O próximo cartão antes de a ação subir: depois, a ordem na tela seria a da corrida entre as
        // duas threads.
        self.show_pending()?;
        self.run(id)
    }

    /// A frente atual, com as ligadas a ela.
    fn front(&self, ws: &str) {
        let task = self.opened.clone().filter(|o| o.id == ws);
        let links = match task {
            Some(_) => vec![],
            None => fronts::linked(self.cfg, ws)
                .into_iter()
                .map(|(ws, why)| Linked { ws, why })
                .collect(),
        };
        self.out(Out::Front {
            ws: ws.into(),
            links,
            task,
        });
    }

    /// `/abrir <id>` (o que «abrir» e «responder» mandam): a conversa da tarefa, numa frente só dela
    /// que não entra no roteador; o resultado é o cartão. Com o trabalho esperando o operador, o
    /// cartão é a pergunta. A conversa de um trabalho é com ele (`handle`, `talk`), em qualquer estado.
    fn open_task(&mut self, id: &str) -> Res<()> {
        if id.is_empty() || id.contains(['/', '.']) {
            self.note(Level::Text, "diga a tarefa: /abrir <id>");
            return Ok(());
        }
        let s = match tasks::by_id(self.cfg, id) {
            Ok((_, s)) => s,
            Err(e) => {
                self.note(Level::Text, e.to_string());
                return Ok(());
            }
        };
        if s.task.state == "rodando" && !matches!(s.task.kind.as_str(), "pesquisa" | "trabalho") {
            self.note(
                Level::Text,
                format!(
                    "«{}» ainda está rodando: abra quando ela terminar",
                    s.task.title
                ),
            );
            return Ok(());
        }
        let back = match &self.opened {
            Some(o) => o.back.clone(),
            None => self
                .current
                .as_ref()
                .map_or(fronts::GERAL.to_string(), |(w, _)| w.clone()),
        };
        self.opened = Some(Opened::of(&s, back));
        self.current = Some((id.to_string(), time::now_ms()));
        self.front(id);
        self.talked.remove(id);
        self.talk();
        Ok(())
    }

    /// `/frente` na conversa de uma tarefa, ou «← conversa principal»: volta à frente de antes.
    fn close_task(&mut self) {
        let Some(o) = self.opened.take() else {
            return;
        };
        self.current = Some((o.back.clone(), time::now_ms()));
        // A frente antes da nota: a tela já voltou à conversa principal quando a nota chega.
        self.front(&o.back);
        self.note(
            Level::Dim,
            format!("→ {} · de volta à conversa principal", o.back),
        );
    }

    fn decided(&self, id: i64, status: &str, line: String) {
        self.out(Out::Decided {
            id,
            status: status.into(),
            line,
            link: None,
            retry: false,
            check: false,
        });
    }

    /// O cartão de uma proposta, como está no banco agora: é o que a aprovação vai valer. As teclas são
    /// dele se nenhum outro as tem.
    fn card(&mut self, id: i64) -> Res<Out> {
        let p = actions::get(&self.c, id)?;
        let near = self.near.filter(|n| self.pending.contains(n));
        self.covered = near.is_some_and(|n| n != id);
        self.near = near.or(Some(id));
        self.guard = Some(Instant::now());
        self.warned = false;
        self.seen.insert(id, p.args_hash.clone());
        let mut card = card_out(&p)?;
        if let Out::Proposal { boards, .. } = &mut card {
            *boards = match p.kind.as_str() {
                "card" => cards::boards(&self.c, &p)?,
                release::KIND => release::versions(&p),
                _ => vec![],
            };
        }
        // Um que não é de agora diz de quando é. O app faz a conta dele (`at`), que muda com o relógio.
        if let Out::Proposal { lines, .. } = &mut card
            && let Some(age) = age(p.at, time::now_ms(), self.cfg.tz_hours)
        {
            lines[0] = format!("{} · {age}", lines[0]);
        }
        Ok(card)
    }

    /// Mostra o cartão. O que volta à tela igual não se grava de novo na conversa.
    fn show(&mut self, id: i64) -> Res<()> {
        let before = self.seen.get(&id).cloned();
        let card = self.card(id)?;
        match before == self.seen.get(&id).cloned() {
            true => {
                self.tx.show(card);
            }
            false => self.out(card),
        }
        Ok(())
    }

    /// Decidido um, outro dos que ainda esperam volta para perto da caixa: o que já tinha as teclas, ou o
    /// último.
    fn show_pending(&mut self) -> Res<()> {
        let near = self.near.filter(|id| self.pending.contains(id));
        match near.or(self.pending.last().copied()) {
            Some(id) => self.show(id),
            None => Ok(()),
        }
    }

    /// Os cartões que esperam, para o cérebro: sem isto ele proporia de novo o que já espera, e uma
    /// correção deixaria dois cartões. Só o número e o tipo, porque o texto pode citar terceiros.
    /// O pedido de trabalho desta frente que espera vai junto (`order::reminder`).
    fn waiting_cards(&self, ws: &str) -> Res<String> {
        let list: Vec<String> = self
            .pending
            .iter()
            .filter_map(|&id| actions::get(&self.c, id).ok())
            .map(|p| format!("{} ({})", p.id, actions::title(&p.kind)))
            .collect();
        if list.is_empty() {
            return Ok(String::new());
        }
        Ok(format!(
            "[leme · cartões que esperam a decisão do operador: {}. Já estão propostos: o que um deles pede \
             não precisa de outro cartão. Para corrigir um, proponha o certo com substitui; o que perdeu o \
             sentido sai com retirar_cartao.{}]\n",
            list.join("; "),
            order::reminder(&self.c, ws)?
        ))
    }

    /// A decisão de um cartão desta conversa. Só a proposta pendente aqui se decide; o segundo clique
    /// ou Enter numa que já roda ou acabou não faz nada, e não diz nada.
    fn decide(&mut self, id: i64, choice: Choice, text: Option<String>) -> Res<()> {
        match choice {
            Choice::Cancel => {
                self.cancel(id);
                return Ok(());
            }
            Choice::Retry => return self.retry_run(id),
            Choice::Restore => {
                self.settled()?;
                return match actions::restore(&self.c, self.cfg, id) {
                    Ok(()) => self.wait(id),
                    Err(e) => {
                        self.note(Level::Warn, e.to_string());
                        // Um botão que ficou para trás (outra janela, o trabalho que já começou) sai.
                        chain_lines(&self.c, id)
                            .into_iter()
                            .for_each(|o| self.out(o));
                        Ok(())
                    }
                };
            }
            _ => {}
        }
        self.settled()?;
        if !self.pending.contains(&id) {
            // Só uma proposta que não existe, ou que o motor não tem esperando, merece o aviso.
            if actions::get(&self.c, id).is_ok_and(|p| p.status == "pendente")
                || actions::get(&self.c, id).is_err()
            {
                self.note(
                    Level::Warn,
                    format!("a proposta {id} não está esperando decisão"),
                );
            }
            return Ok(());
        }
        match (choice, text.filter(|t| !t.trim().is_empty())) {
            (Choice::Approve | Choice::Once, typed) => {
                let folder = actions::get(&self.c, id)?.kind == "liberar";
                let once = choice == Choice::Once;
                let marked = match (folder, once) {
                    (true, _) => actions::set_once(&self.c, id, once),
                    (false, true) => Err("só a liberação de uma pasta vale por uma vez".into()),
                    (false, false) => Ok(()),
                };
                if let Err(e) = marked {
                    self.note(Level::Warn, e.to_string());
                    return self.show(id);
                }
                let seen = self.seen.get(&id).cloned();
                self.approve(Approval { id, typed, seen })?;
            }
            (Choice::Refuse, _) => {
                if let Err(e) = actions::decide(&self.c, self.cfg, id, "recusada") {
                    self.note(Level::Warn, e.to_string());
                    return self.show(id);
                }
                self.gone(id);
                self.guard = Some(Instant::now());
                self.decided(id, "recusada", format!("proposta {id} recusada"));
                self.show_pending()?;
            }
            (Choice::Edit, Some(t)) => {
                actions::edit_text(&self.c, self.cfg, id, t.trim())?;
                self.show(id)?;
            }
            (Choice::Edit, None) if !actions::editable(&actions::get(&self.c, id)?) => {
                self.note(Level::Warn, actions::NOT_EDITABLE);
            }
            (Choice::Edit, None) => {
                self.editing = Some(id);
                self.note(Level::Text, "texto novo, numa linha:");
            }
            (Choice::Board, to) => {
                let to = to.as_deref().unwrap_or_default();
                let ran = match actions::get(&self.c, id)?.kind.as_str() {
                    release::KIND => release::swap(&self.c, self.cfg, id, to),
                    _ => cards::swap(&self.c, self.cfg, id, to),
                };
                match ran {
                    Ok(()) => self.show(id)?,
                    Err(e) => self.note(Level::Warn, e.to_string()),
                }
            }
            (Choice::Cancel | Choice::Retry | Choice::Restore, _) => {}
        }
        Ok(())
    }

    /// As canceladas antes da escrita voltam a esperar a decisão, com o cartão e os botões.
    fn reopen(&mut self) {
        while let Ok(id) = self.back.1.try_recv() {
            let _ = self.wait(id);
        }
    }

    /// Cancela a ação que roda, se a escrita ainda não passou pelo portão. Depois dela não há
    /// cancelar, e o pedido não faz nada.
    /// `None`: não há o que cancelar (acabou, ou não é cancelável); `Some(false)`: tarde demais, a
    /// escrita já passou pelo portão, e a tela volta a «executando» na hora.
    fn cancel(&self, id: i64) -> Option<bool> {
        let w = self.acts.lock().unwrap().get(&id).cloned()?;
        let ok = w.cancel();
        if !ok {
            self.out(Out::Running { id, cancel: false });
            self.note(
                Level::Dim,
                "tarde demais para cancelar: a escrita já passou do portão",
            );
        }
        Some(ok)
    }

    /// «Tentar de novo» numa ação que falhou antes de escrever: o T3 volta a esperar o nome digitado,
    /// o resto roda de novo com o texto que o operador já tinha aprovado. Uma `incerta` nunca volta.
    fn retry_run(&mut self, id: i64) -> Res<()> {
        if self.unplugged_from(id)? && actions::get(&self.c, id)?.status == "falhou" {
            self.out(Out::Decided {
                id,
                status: "falhou".into(),
                line: "sem rede: nada foi feito. Tente de novo quando ela voltar".into(),
                link: None,
                retry: true,
                check: false,
            });
            self.probe();
            return Ok(());
        }
        // Outro cartão da troca já saiu: a linha perde o botão, que não volta a valer.
        if let Some((_, sent)) = actions::sent_beside(&self.c, id)? {
            self.out(Out::Decided {
                id,
                status: "falhou".into(),
                line: format!("nada foi refeito: outro cartão desta troca {sent}"),
                link: None,
                retry: false,
                check: false,
            });
            return Ok(());
        }
        match actions::retry(&self.c, self.cfg, id) {
            Err(e) => self.note(Level::Warn, e.to_string()),
            Ok(p) if p.status == "pendente" => self.wait(id)?,
            Ok(_) => {
                self.guard = Some(Instant::now());
                self.run(id)?;
            }
        }
        Ok(())
    }

    /// Executa uma aprovada numa thread: o envio e o card sobem um trabalhador, o merge chama o
    /// `gh`, e a conversa não para por eles. O envio, o card e o merge são tarefas do painel enquanto
    /// rodam, com o resultado no fim. A tela sabe na hora (`Running`); o «feito» chega assim que a
    /// escrita volta, com o link, e a conferência chega atrás (`Checked`), sem segurar nada. As
    /// pré-condições são conferidas de novo em `actions::execute`.
    fn run(&mut self, id: i64) -> Res<()> {
        let cfg = self.cfg.clone();
        let p = actions::get(&self.c, id)?;
        let task = action_task(&cfg, &p)?;
        let (cancel, kind, ws) = (actions::cancelable(&p.kind), p.kind.clone(), p.ws.clone());
        // Com o trabalho desligado, ou com a regra que mudou depois do cartão, tentar de novo só
        // repetiria a recusa.
        let job = matches!(p.kind.as_str(), "trabalho" | "liberar");
        let retry = p.kind != "regra" && !(job && agents::jobs_on(&cfg).is_err());
        let (tx, acting, acts, back) = (
            self.tx.clone(),
            self.acting.clone(),
            self.acts.clone(),
            self.back.0.clone(),
        );
        acting.fetch_add(1, Ordering::SeqCst);
        let watch = Arc::new(worker::Watch::new({
            let tx = tx.clone();
            move || {
                tx.send(Out::Running { id, cancel: false });
            }
        }));
        if cancel {
            acts.lock().unwrap().insert(id, watch.clone());
        }
        self.out(Out::Running { id, cancel });
        chain_lines(&self.c, id)
            .into_iter()
            .for_each(|o| self.out(o));
        std::thread::spawn(move || {
            let ran = db::open(&cfg.db_path()).and_then(|c| {
                actions::execute(&c, &cfg, id, |p| match p.kind.as_str() {
                    "envio" => slack::send(&cfg, &p.args, Some(&watch)),
                    "trabalho" => {
                        agents::launch(&cfg, &p.args).map(|s| actions::Done::new(s, None))
                    }
                    // A etapa que o botão mostrava: confere que ainda espera, abre a pasta e começa.
                    "liberar" if p.args.get("etapa").is_some() => {
                        agents::start_released(&cfg, &c, p).map(|s| actions::Done::new(s, None))
                    }
                    "liberar" => {
                        trust::open(&cfg, &c, p)?;
                        if !p.once {
                            return agents::launch(&cfg, &p.args)
                                .map(|s| actions::Done::new(s, None));
                        }
                        let mut args = p.args.clone();
                        args["liberou"] = p.id.into();
                        let said = agents::launch(&cfg, &args)
                            .inspect_err(|_| drop(trust::unused(&c, p.id)))?;
                        let said = format!("{said}; a pasta foi liberada só para ele");
                        Ok(actions::Done::new(said, None))
                    }
                    "card" => cards::create(&c, &cfg, p, Some(&watch)),
                    cards::CHANGE => cards::change(&c, &cfg, p),
                    "merge" => merge::run(&cfg, &p.args).map_err(|e| {
                        // Recusado só por uma regra do repositório: o cartão volta oferecendo o bypass.
                        let stale = matches!(e.downcast_ref(), Some(actions::Halt::Stale(_)));
                        match stale && p.args["recusado"] != true {
                            true => actions::rewrite(&c, &cfg, p.id, &merge::with_bypass(&p.args))
                                .err()
                                .unwrap_or(e),
                            false => e,
                        }
                    }),
                    release::KIND => release::publish(&cfg, p),
                    "regra" => crate::rules::run(&cfg, &p.args),
                    "conferencia" => checked_run(&cfg, &p.args, task.as_deref()),
                    "pesquisa" => web_research(&cfg, p),
                    k => Err(format!("o leme ainda não executa «{k}»").into()),
                })
            });
            acts.lock().unwrap().remove(&id);
            let end = |state: &str, summary: &str, link: Option<actions::Link>| {
                if let Some(path) = &task {
                    let _ = tasks::edit(path, |s| {
                        s.task.ended_at = Some(time::now_ms());
                        s.task.state = state.into();
                        s.task.summary = Some(summary.into());
                        s.task.link = link;
                        Ok(())
                    });
                }
            };
            match ran {
                Ok(done) => {
                    end("pronto", &done.said, done.link.clone());
                    // O trabalho está no painel, mas não começou: o cartão não diz que subiu.
                    let stuck = done.said.contains(agents::STUCK);
                    tx.send(Out::Decided {
                        id,
                        status: if stuck { "falhou" } else { "feita" }.into(),
                        line: format!("{}{}", if stuck { "" } else { "✓ " }, done.said),
                        link: done.link.clone(),
                        retry: false,
                        check: done.check.is_some(),
                    });
                    if let Some(check) = done.check {
                        let line = check();
                        let ok = line.starts_with("conferido");
                        if let Ok(c) = db::open(&cfg.db_path()) {
                            let _ = actions::checked(&c, &cfg, id, &line);
                        }
                        end(
                            "pronto",
                            &format!("{} · {line}", done.said),
                            done.link.clone(),
                        );
                        tx.send(Out::Checked { id, line, ok });
                    }
                }
                Err(e) => match e.downcast_ref::<actions::Halt>() {
                    Some(actions::Halt::Cancelled) => {
                        end(
                            "parado",
                            "cancelado antes de escrever: nada foi feito",
                            None,
                        );
                        let _ = back.send(id);
                    }
                    Some(actions::Halt::Stale(why)) => {
                        end("parado", why, None);
                        tx.send(Out::Note {
                            level: Level::Warn,
                            text: why.clone(),
                            ws: ws.clone(),
                        });
                        let _ = back.send(id);
                    }
                    Some(actions::Halt::Unsure(why)) => {
                        end("parado", why.lines().next().unwrap_or(why), None);
                        tx.send(Out::Decided {
                            id,
                            status: "incerta".into(),
                            line: db::say(why),
                            link: None,
                            retry: false,
                            check: false,
                        });
                    }
                    None => {
                        let why = actions::why(&kind, e.as_ref());
                        end("falhou", &why, None);
                        tx.send(Out::Decided {
                            id,
                            status: "falhou".into(),
                            line: why,
                            link: None,
                            retry,
                            check: false,
                        });
                    }
                },
            }
            // O fim muda o que os trocados dizem: o que falhou ou foi cancelado devolve o «trazer de volta».
            if let Ok(c) = db::open(&cfg.db_path()) {
                for o in chain_lines(&c, id) {
                    tx.send(o);
                }
            }
            acting.fetch_sub(1, Ordering::SeqCst);
        });
        Ok(())
    }

    /// A tela de memória com o último pedido dela. Os fatos da lista sem selo recente se conferem
    /// numa thread (cada um é um `gh`), e a lista vai de novo quando os selos chegam, se a tela não
    /// pediu outra no meio.
    fn show_memory(&mut self, note: Option<String>) -> Res<()> {
        let Some(ask) = self.memory.clone() else {
            return Ok(());
        };
        let (mut m, stale) = memory::list(&self.c, self.cfg, &ask)?;
        m.note = note;
        self.out(Out::Memory { memory: m });
        let turn = self.asked.fetch_add(1, Ordering::SeqCst) + 1;
        if stale.is_empty() {
            return Ok(());
        }
        let (cfg, tx, asked) = (self.cfg.clone(), self.tx.clone(), self.asked.clone());
        std::thread::spawn(move || {
            let again = db::open(&cfg.db_path()).and_then(|c| {
                memory::seal(&c, &cfg, &stale)?;
                memory::list(&c, &cfg, &ask)
            });
            if let Ok((m, _)) = again
                && asked.load(Ordering::SeqCst) == turn
            {
                tx.send(Out::Memory { memory: m });
            }
        });
        Ok(())
    }

    /// Os eventos gravados depois de `seen`, um `Out::Event` cada.
    fn new_events(&self, seen: &mut i64) -> Res<()> {
        let (outs, last) = scan_events(self.cfg, &self.c, *seen)?;
        *seen = last;
        for o in outs {
            self.out(o);
        }
        Ok(())
    }
}

/// Os eventos depois de `seen`, como a conversa os mostra: a hora, a frente e a linha, o «abrir» e a
/// tarefa de que falam. O demo os usa para montar uma conversa de antes.
pub fn events_after(cfg: &Config, c: &Connection, seen: i64) -> Res<Vec<Out>> {
    Ok(scan_events(cfg, c, seen)?.0)
}

/// Os eventos que ficam fora da conversa: o vigia dos PRs (a linha «PRs esperam você» os substitui) e
/// o merge. Eles continuam no banco, na memória e no resumo do dia.
fn hidden(kind: &str) -> bool {
    matches!(kind, "github" | "merge")
}

/// `events_after`, e o id do último evento lido, mesmo o que não aparece.
fn scan_events(cfg: &Config, c: &Connection, seen: i64) -> Res<(Vec<Out>, i64)> {
    let tz = cfg.tz_hours;
    let today = time::day_start(time::now_ms(), tz);
    type Row = (i64, i64, Option<String>, String, String, String);
    let rows: Vec<Row> = c
        .prepare_cached(
            "SELECT id, at, ws, kind, coalesce(ref, ''), coalesce(payload, '') FROM event
             WHERE id > ?1 ORDER BY id",
        )?
        .query_map([seen], |r| {
            Ok((
                r.get(0)?,
                r.get(1)?,
                r.get(2)?,
                r.get(3)?,
                r.get(4)?,
                r.get(5)?,
            ))
        })?
        .collect::<Result<_, _>>()?;
    // O resumo do dia mostra, numa linha, os eventos da mesma passada que ele cobre.
    let covered: HashSet<i64> = rows
        .iter()
        .filter(|r| r.3 == "resumo")
        .filter_map(|r| serde_json::from_str::<Value>(&r.5).ok())
        .flat_map(|p| {
            p["cobre"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_i64)
                .collect::<Vec<_>>()
        })
        .collect();
    let mut out = Vec::with_capacity(rows.len());
    let last = rows.last().map_or(seen, |r| r.0);
    for (id, at, ws, kind, reference, payload) in rows {
        if covered.contains(&id) || hidden(&kind) {
            continue;
        }
        let when = time::minute(at, tz);
        let when = if at >= today { &when[11..] } else { &when };
        // O evento que traz a própria linha (`linha` no payload) a mostra no lugar do tipo e da
        // referência.
        let p = serde_json::from_str::<Value>(&payload).unwrap_or_default();
        let what = p["linha"]
            .as_str()
            .map(String::from)
            .unwrap_or_else(|| format!("{kind} {reference}"));
        let line = match &ws {
            Some(w) => format!("{when} · {w} · {what}"),
            None => format!("{when} · {what}"),
        };
        // O fim de uma ação leva ao link do que ela criou; o de outra tarefa, ao resultado dela; a
        // pergunta, à conversa onde se responde.
        let made = (kind == "tarefa")
            .then(|| tasks::load(&tasks::path(cfg, tasks::task_of(&reference))).ok())
            .flatten()
            .filter(|s| {
                matches!(
                    s.task.kind.as_str(),
                    "card" | "mensagem" | "merge" | release::TASK
                )
            });
        let link = match &made {
            Some(s) => s.task.link.clone(),
            None if kind == crate::espera::KIND => p["link"]["url"].as_str().map(|url| Link {
                url: url.into(),
                label: p["link"]["label"].as_str().unwrap_or_default().into(),
            }),
            None if kind == "pr" => Some(Link {
                url: reference.clone(),
                label: "GitHub".into(),
            }),
            None => None,
        };
        let open = match kind.as_str() {
            "tarefa" if made.is_some() => None,
            "tarefa" => Some(format!("/abrir {}", tasks::task_of(&reference))),
            "pergunta" => p["tarefa"].as_str().map(|t| format!("/abrir {t}")),
            _ => None,
        };
        let task = match kind.as_str() {
            "tarefa" | "trabalho" | "pesquisa" | "analise" => {
                Some(tasks::task_of(&reference).to_string())
            }
            "pergunta" | "pr" => p["tarefa"].as_str().map(String::from),
            _ => None,
        };
        let day = kind == "resumo";
        out.push(Out::Event {
            id,
            at,
            ws,
            kind,
            reference,
            line,
            open,
            link,
            task,
            detail: watch::detail(&p),
            items: if day { watch::day_items(&p) } else { vec![] },
            since: p["desde"].as_i64().filter(|_| day),
        });
    }
    Ok((out, last))
}

/// O que os cartões trocados da cadeia de `id` dizem agora: com «trazer de volta» (`tirada`), ou sem ele
/// (`retirada`) quando algo da cadeia já saiu.
fn chain_lines(c: &Connection, id: i64) -> Vec<Out> {
    actions::chain_lines(c, id)
        .unwrap_or_default()
        .into_iter()
        .map(|(id, back, line)| Out::Decided {
            id,
            status: if back { "tirada" } else { "retirada" }.into(),
            line,
            link: None,
            retry: false,
            check: false,
        })
        .collect()
}

/// O caminho até a tela, que grava em `tela.jsonl` o que ela mostra: só acréscimo, 0600, uma linha
/// inteira por escrita e os segredos redigidos. O app e a TUI abertos juntos sobem dois núcleos que
/// gravam no mesmo arquivo; cada escrita é uma linha inteira, então as linhas dos dois se alternam,
/// sem se cortar.
#[derive(Clone)]
struct Screen {
    tx: Sender<Out>,
    /// O mesmo arquivo para o motor e as threads dos turnos.
    file: Option<Arc<File>>,
}

impl Screen {
    /// Sem o arquivo (disco cheio, permissão), a conversa segue, só não volta ao reabrir.
    fn open(path: &Path, tx: Sender<Out>) -> Screen {
        let file = crate::platform::open_private(
            std::fs::OpenOptions::new()
                .read(true)
                .append(true)
                .create(true),
            path,
        )
        .ok()
        .map(Arc::new);
        // Uma queda no meio da escrita deixa a última linha sem o fim: a próxima começa numa nova,
        // para não colar nela e se perder junto.
        if let Some(mut f) = file.as_deref() {
            let mut last = [0u8; 1];
            if f.seek(SeekFrom::End(-1)).is_ok()
                && f.read_exact(&mut last).is_ok()
                && last[0] != b'\n'
            {
                let _ = f.write_all(b"\n");
            }
        }
        Screen { tx, file }
    }

    /// Manda à tela e grava o que é da conversa; devolve se a tela ainda estava lá. Os passos ao vivo
    /// não se gravam (a linha do fim do turno os traz dobrados), nem o ocupado, a frente e o fim, que
    /// são estado desta execução.
    fn send(&self, o: Out) -> bool {
        let kept = !matches!(
            o,
            Out::Steps { .. }
                | Out::Partial { .. }
                | Out::Busy { .. }
                | Out::Queue { .. }
                | Out::Got { .. }
                | Out::Asking { .. }
                | Out::Front { .. }
                | Out::Side { .. }
                | Out::Talk { .. }
                | Out::Task { .. }
                | Out::TaskGone { .. }
                | Out::Settings { .. }
                | Out::Rules { .. }
                | Out::Agenda { .. }
                | Out::Sessions { .. }
                | Out::Waiting { .. }
                | Out::Prs { .. }
                | Out::Offline { .. }
                | Out::Welcome { .. }
                | Out::Image { .. }
                | Out::Memory { .. }
                | Out::Transcript { .. }
                | Out::VoiceStatus { .. }
                | Out::Quit
        );
        if let Some(mut f) = self.file.as_deref()
            && kept
            && let Ok(mut v) = serde_json::to_value(&o)
        {
            redact_strings(&mut v);
            let _ = f.write_all(format!("{v}\n").as_bytes());
        }
        self.tx.send(o).is_ok()
    }

    /// Só manda: a conversa que veio do arquivo e a linha de abertura.
    fn show(&self, o: Out) {
        let _ = self.tx.send(o);
    }
}

pub fn redact_strings(v: &mut Value) {
    match v {
        Value::String(s) => *s = redact::redact(s).into_owned(),
        Value::Array(a) => a.iter_mut().for_each(redact_strings),
        Value::Object(m) => m.values_mut().for_each(redact_strings),
        _ => {}
    }
}

/// A conversa de `tela.jsonl` desde o último `/clear`, com no máximo `keep` mensagens do operador,
/// pronta para a tela. Uma linha que não se lê (cortada por uma queda) fica de fora. Um cartão sem
/// decisão gravada volta sem as teclas e expirado; o que ainda espera no banco, o `core` tira daqui e
/// mostra no fim, como ele está. Um evento que dois núcleos gravaram (o app e a TUI juntos) aparece uma
/// vez.
// ponytail: lê o arquivo inteiro a cada abertura (~100 KB por dia de conversa); anos dele pedem ler
// só o fim, de trás para a frente.
pub fn saved(path: &Path, keep: usize) -> Vec<Out> {
    // Lossy: uma queda no meio de um caractere não pode esconder a conversa inteira.
    let bytes = std::fs::read(path).unwrap_or_default();
    let text = String::from_utf8_lossy(&bytes);
    let mut outs = Vec::new();
    let mut mine = 0;
    for line in text.lines().rev() {
        let Ok(o) = serde_json::from_str::<Out>(line) else {
            continue;
        };
        match o {
            Out::Clear => break,
            Out::Mine { .. } => mine += 1,
            _ => {}
        }
        outs.push(o);
        if mine == keep {
            break;
        }
    }
    outs.reverse();
    let decided: HashSet<i64> = outs
        .iter()
        .filter_map(|o| match o {
            Out::Decided { id, .. } => Some(*id),
            _ => None,
        })
        .collect();
    // O último «executando» de cada cartão: um cartão que voltou a esperar depois dele (cancelado antes
    // da escrita) não ficou no meio de nada.
    let started: HashMap<i64, usize> = outs
        .iter()
        .enumerate()
        .filter_map(|(i, o)| match o {
            Out::Running { id, .. } => Some((*id, i)),
            _ => None,
        })
        .collect();
    // O cartão editado vem de novo com o mesmo id: a expiração vai depois do último.
    let last: HashMap<i64, usize> = outs
        .iter()
        .enumerate()
        .filter_map(|(i, o)| match o {
            Out::Proposal { id, .. } => Some((*id, i)),
            _ => None,
        })
        .collect();
    let mut events = HashSet::new();
    let mut shown = Vec::with_capacity(outs.len());
    for (i, mut o) in outs.into_iter().enumerate() {
        let mut expired = None;
        match &mut o {
            Out::Event { id, .. } if !events.insert(*id) => continue,
            // As linhas antigas do vigia não voltam como uma pilha.
            Out::Event { kind, .. } if hidden(kind) => continue,
            Out::Proposal { id, lines, .. } => {
                if lines
                    .last()
                    .is_some_and(|l| l.starts_with("Enter ") || l == "roda direto")
                {
                    lines.pop();
                }
                if !decided.contains(id) && last[id] == i {
                    expired = Some(*id);
                }
            }
            _ => {}
        }
        shown.push(o);
        if let Some(id) = expired {
            // Uma que já rodava quando o núcleo fechou: não se sabe se a escrita saiu.
            shown.push(if started.get(&id).is_some_and(|&r| r > i) {
                Out::Decided {
                    id,
                    status: "incerta".into(),
                    line: "o leme fechou no meio e não sei se saiu: confira no destino antes de pedir de novo"
                        .into(),
                    link: None,
                    retry: false,
                    check: false,
                }
            } else {
                Out::Decided {
                    id,
                    status: "expirada".into(),
                    line: format!(
                        "proposta {id} expirou: era de uma execução anterior, nada foi feito"
                    ),
                    link: None,
                    retry: false,
                    check: false,
                }
            });
        }
    }
    shown
}

/// De quando é um cartão que não é de agora (mais de uma hora): «de hoje às 14:10», «de ontem às 14:10»,
/// «de 14/12 às 19:07».
fn age(at: i64, now: i64, tz: i64) -> Option<String> {
    if at == 0 || now - at < 3_600_000 {
        return None;
    }
    if time::day_start(at, tz) == time::day_start(now, tz) {
        return Some(format!("de hoje às {}", &time::minute(at, tz)[11..]));
    }
    Some(format!("de {}", watch::when(at, now, tz)))
}

/// O cartão de uma proposta, como a tela o recebe.
fn card_out(p: &actions::Proposal) -> Res<Out> {
    let id = p.id;
    let t = actions::tier(&p.kind);
    let text = actions::shown(p);
    let (summary, whole) = actions::summary(&text, p.kind == "card");
    let hidden = actions::hidden(&text, p.kind == "card", &summary, whole);
    let checks: Vec<String> = serde_json::from_value(p.args["checks"].clone()).unwrap_or_default();
    let bad = checks
        .iter()
        .filter(|c| actions::bad_check(c))
        .cloned()
        .collect();
    let (verb, doing, done) = match crate::improve::is(&p.args) {
        true if p.kind == "trabalho" => ("Começar", "Começando…", "Começou"),
        _ if p.kind == "merge" && p.args["bypass"] == true => {
            ("Fazer merge com bypass", "Fazendo merge…", "Merge feito")
        }
        _ => actions::verbs(&p.kind),
    };
    // O feito de um card já diz o que foi: é a linha que fica na conversa.
    let done = match p.kind.as_str() {
        cards::CHANGE => cards::said(&p.args),
        _ => done.into(),
    };
    Ok(Out::Proposal {
        id,
        from: p.from.clone(),
        ws: p.ws.clone(),
        at: p.at,
        kind: p.kind.clone(),
        title: actions::headline(p),
        tier: format!("{t:?}"),
        to: actions::target(p),
        sent: (p.kind == "envio").then(|| slack::for_connector(&text)),
        text,
        rationale: p.rationale.clone(),
        // Num T2 ou T3 o Enter é a regra: a tela só avisa quando o turno leu de fora.
        contaminated: p.contaminated && (t == actions::Tier::T1 || p.outside),
        needs_enter: actions::needs_enter(t, p.contaminated, p.asked),
        lines: actions::card_lines(p),
        confirm: actions::confirm(p).map(String::from),
        alt: p.args["alternativa"].as_str().map(String::from),
        boards: vec![],
        once: p.kind == "liberar",
        checks,
        bad,
        detail: actions::detail(p),
        verb: verb.into(),
        doing: doing.into(),
        done,
        summary,
        whole,
        warn: actions::warning(p),
        swap: actions::swap(p),
        editable: actions::editable(p),
        cancelable: actions::cancelable(&p.kind),
        tier_label: match p.kind.as_str() {
            "liberar" => "muda a sua configuração".into(),
            "trabalho" if crate::improve::is(&p.args) => match crate::improve::merges(&p.args) {
                true => {
                    "vai até o fim sem perguntar de novo; publicar a versão nova continua com você"
                }
                false => "vai até o PR; o merge e a versão nova continuam com você",
            }
            .into(),
            _ => actions::tier_words(t).into(),
        },
        opens: p.args["rotulo"].as_str().and_then(actions::clean_label),
        // A pergunta que vai à web se lê inteira.
        open: t == actions::Tier::T3
            || p.kind == "pesquisa"
            || hidden.as_ref().is_some_and(|h| h.1),
        hides: hidden.map(|h| h.0),
        images: serde_json::from_value(p.args["imagens"].clone()).unwrap_or_default(),
        scene: p.args["cena"].as_str().map(String::from),
    })
}

/// O aviso de que o arquivo das regras não se lê.
fn rules_unread(e: &str) -> String {
    format!("não li as suas regras de trabalho, e até o arquivo ser corrigido valem as padrão: {e}")
}

/// A tarefa de uma ação aprovada que roda ao lado (o envio, o card, o merge), gravada antes de ela
/// começar: o painel a mostra rodando, viva enquanto o núcleo que a roda estiver. O trabalho não
/// precisa: ele grava a dele ao começar.
fn action_task(cfg: &Config, p: &actions::Proposal) -> Res<Option<std::path::PathBuf>> {
    let kind = match p.kind.as_str() {
        "envio" => "mensagem",
        "card" | "merge" => p.kind.as_str(),
        cards::CHANGE => "card",
        "conferencia" => "conferência",
        _ => return Ok(None),
    };
    let now = time::now_ms();
    let first = p.args["texto"].as_str().unwrap_or_default().lines().next();
    let title = match kind {
        "merge" => p.args["alvo"].as_str().unwrap_or("?").to_string(),
        "conferência" => actions::target(p),
        _ if p.kind == cards::CHANGE => actions::headline(p),
        // Sem as marcas do texto («*negrito*»), que num título aparecem cruas.
        _ => context::cut(first.unwrap_or("?").replace('*', "").trim(), 80),
    };
    let s = tasks::Saved {
        task: Task {
            id: tasks::new_id(&p.kind, now),
            kind: kind.into(),
            title,
            ws: Some(p.ws.clone()),
            state: "rodando".into(),
            place: actions::target(p),
            started_at: now,
            detail: vec![format!("proposta {} · {}", p.id, actions::title(&p.kind))],
            proposal: Some(p.id),
            ..Task::default()
        },
        nucleo: Some(std::process::id()),
        limpa: !p.contaminated,
        ..tasks::Saved::default()
    };
    let path = tasks::path(cfg, &s.task.id);
    tasks::save(&path, &s)?;
    Ok(Some(path))
}

/// A conferência que o operador liberou: roda o comando dele com o texto que o cartão mostrou. A
/// saída inteira fica na tarefa, como texto de terceiros: a próxima mensagem a leva ao cérebro, e o
/// turno que a recebe fica contaminado (`context::results`).
fn checked_run(cfg: &Config, args: &Value, task: Option<&Path>) -> Res<actions::Done> {
    let s = |k: &str| args[k].as_str().unwrap_or_default();
    let out = crate::verify::run(cfg, s("nome"), s("texto"))?;
    if let Some(path) = task {
        let mut t = tasks::load(path)?;
        t.task.text = Some(out.clone());
        t.web = true;
        tasks::save(path, &t)?;
    }
    let head = out.lines().next().unwrap_or_default().trim_end_matches(':');
    Ok(actions::Done::new(
        format!("conferência rodada: {head}"),
        None,
    ))
}

/// Começa a pesquisa na web que esperava o Enter, com a pergunta do cartão. Ela grava a própria tarefa.
fn web_research(cfg: &Config, p: &actions::Proposal) -> Res<actions::Done> {
    let question = actions::plain_text(p.args["texto"].as_str().unwrap_or_default())?;
    crate::research::start(
        cfg,
        &question,
        p.args["titulo"].as_str(),
        &[],
        true,
        p.args["complexo"] == true,
        &json!({"ws": p.ws, "nucleo": std::process::id(), "de": p.from}),
    )?;
    Ok(actions::Done::new("a pesquisa na web começou", None))
}

/// O registro `turn` do log. `cost` é o custo deste turno e `total` o do processo do cérebro até
/// aqui; um registro sem `total` (de antes de 15/12/2026) traz em `cost` o total do processo.
fn turn_record(at: i64, ws: &str, session: &str, model: &str, out: &TurnOut) -> Value {
    json!({
        "t": "turn", "at": at, "ws": ws, "session": session, "model": model, "cost": out.cost,
        "total": out.total,
        "secs": out.secs, "tools": out.tools.len(), "interrupted": out.interrupted,
        "write": out.first["cache_creation_input_tokens"], "read": out.first["cache_read_input_tokens"],
        "models": out.models, "forte": out.thought,
    })
}

fn plural(n: usize, word: &str) -> String {
    format!("{n} {word}{}", if n == 1 { "" } else { "s" })
}

fn comma(x: f64, decimals: usize) -> String {
    format!("{x:.decimals$}").replace('.', ",")
}

/// A espécie de um passo, para contar: o nome da ferramenta (já normalizando nomes do `agy`), e a
/// de comandos pelo que ela lê (um PR, uma issue, o histórico).
pub fn key(name: &str, input: &Value) -> String {
    let (norm, norm_input) = crate::agy::normalize_tool(name, input);
    if let Some(k) = connector(&norm) {
        return k.into();
    }
    if norm != "Bash" {
        return norm;
    }
    match tasks::source_of(&norm, &norm_input, &[]).map(|s| s.kind) {
        Some(k) if k == "pr" || k == "issue" => format!("Bash:{k}"),
        _ => "Bash:git".into(),
    }
}

/// Uma ferramenta de conector que o cérebro lê direto (o Slack e os cards): o passo é o da leitura
/// de antes, para a linha do turno contar «leu o Slack» e «leu 2 cards» como sempre.
fn connector(name: &str) -> Option<&'static str> {
    let rest = name.strip_prefix("mcp__")?;
    if rest.starts_with("leme__") {
        return None;
    }
    Some(if rest.contains("Slack") {
        "ler_slack"
    } else {
        "ler_cards"
    })
}

/// Um passo em palavras de trabalho, nunca o nome da ferramenta: «consultou a memória», «leu
/// src/importacao.rs», «conferiu acme/loja#12».
pub fn said(name: &str, input: &Value) -> String {
    let (norm, norm_input) = crate::agy::normalize_tool(name, input);
    let norm = connector(&norm).map_or(norm, String::from);
    let quoted = |k: &str| {
        norm_input[k]
            .as_str()
            .filter(|q| !q.trim().is_empty())
            .map(|q| format!(" «{}»", context::cut(q.trim(), 40)))
            .unwrap_or_default()
    };
    // A busca no código é uma expressão regular: só o que se lê como palavras vai à tela.
    let words = || {
        let raw = norm_input["pattern"].as_str().unwrap_or_default();
        let flags = raw.strip_prefix("(?").and_then(|r| r.split_once(')'));
        let own = match flags {
            Some((f, rest)) if f.chars().all(|c| c.is_ascii_lowercase()) => rest,
            _ => raw,
        };
        let own = own
            .replace("\\b", "")
            .replace("\\.", ".")
            .replace('|', " ou ");
        match own.trim() {
            q if q.is_empty()
                || q.contains(['\\', '(', ')', '[', ']', '{', '*', '+', '?', '^', '$']) =>
            {
                String::new()
            }
            q => format!(" «{}»", context::cut(q, 40)),
        }
    };
    let read = tasks::source_of(&norm, &norm_input, &[]);
    match norm.rsplit("__").next().unwrap_or(&norm) {
        "recall" => format!("consultou a memória{}", quoted("texto")),
        "entity" => format!("procurou na memória{}", quoted("entidade")),
        "abrir_memoria" => "abriu uma lembrança".into(),
        "ler_conversa" => "leu uma conversa antiga".into(),
        "Grep" => format!("buscou{} no código", words()),
        "Glob" => format!("listou{}", quoted("pattern")),
        "WebSearch" => format!("buscou na web{}", quoted("query")),
        "Read" | "WebFetch" | "Bash" => match read {
            Some(s) if s.kind == "pr" || s.kind == "issue" => format!("conferiu {}", s.label),
            Some(s) if s.label == "histórico" => "leu o histórico".into(),
            Some(s) => format!("leu {}", s.label),
            None => "leu o histórico".into(),
        },
        "ler_slack" => "leu o Slack".into(),
        "ler_cards" => "leu os cards".into(),
        "propor_envio" => "propôs uma mensagem".into(),
        "propor_card" => "propôs um card".into(),
        "mexer_no_card" => "propôs mexer num card".into(),
        "propor_merge" => "propôs um merge".into(),
        "propor_versao" => "pediu a versão nova".into(),
        "comecar_trabalho" => "subiu um trabalho".into(),
        "aprofundar" => "iniciou uma pesquisa".into(),
        "tarefa" => "leu o resultado de uma tarefa".into(),
        "abrir_analise" => match norm_input["repositorio"].as_str() {
            Some(r) => format!(
                "trabalhou numa análise no {}",
                r.rsplit('/').next().unwrap_or(r)
            ),
            None => "trabalhou numa análise".into(),
        },
        "seguir_analise" => "seguiu na análise".into(),
        "parar_tarefa" => "parou uma tarefa".into(),
        "retirar_cartao" => "tirou um cartão".into(),
        "mudar_regra" => "propôs mudar uma regra de trabalho".into(),
        "guardar_na_memoria" => "guardou na memória".into(),
        "dizer_ao_trabalho" => "deixou uma mensagem para uma tarefa".into(),
        "pensar_fundo" => "pensou a fundo".into(),
        "verificar" => format!("conferiu com{}", quoted("nome")),
        "agendar" => format!("agendou{}", quoted("nome")),
        "agenda" => "leu a agenda".into(),
        "cancelar_agendada" => "cancelou uma ordem agendada".into(),
        _ => "deu um passo".into(),
    }
}

/// Para onde foi o pedido de um turno que acabou sem o cérebro dizer. `card`: um cartão novo espera o
/// Enter. `refused`: ele tentou passá-lo a um trabalho, e o núcleo recusou.
fn fate_of(out: &TurnOut, card: bool, refused: bool) -> (&'static str, &str) {
    // Sem texto depois da última ferramenta, a resposta é o bloco de antes dela.
    let blocks = out.before.iter().rev().map(|(t, _)| t.as_str());
    let mut blocks = std::iter::once(out.text.as_str()).chain(blocks);
    let text = blocks.find(|t| !t.trim().is_empty()).unwrap_or_default();
    let text = text.trim();
    let last = text.lines().last().unwrap_or_default().trim();
    // A pergunta não é sempre a última frase: «Qual das duas eu coloco? O prazo é o de entrega.»
    let question = match last.ends_with('?') {
        true => last,
        false => last.rfind("? ").map_or("", |i| &last[..=i]),
    };
    // Um trabalho ou uma análise está com o pedido: a resposta vem dele.
    let mut tools = out.tools.iter();
    let started = tools.any(|t| t.ends_with("comecar_trabalho") || t.ends_with("_analise"));
    match () {
        _ if out.unplugged() => ("falhou", CUT_OFF),
        _ if out.error.is_some() => ("falhou", ""),
        _ if out.interrupted => ("parado", ""),
        _ if card => ("cartao", ""),
        _ if started => ("trabalho", ""),
        _ if !question.is_empty() => (requests::WAITS, question),
        _ if refused => (requests::WAITS, text.lines().next().unwrap_or_default()),
        _ => ("respondido", ""),
    }
}

/// Tira de `tools` as chamadas que o núcleo recusou (`recusadas` do turno): a linha do fim e o destino do
/// pedido contam só o que valeu, não o card que a trava devolveu nem o trabalho que não começou.
fn discount_refused(tools: &mut Vec<String>, said_list: &mut Vec<String>, turn: &Value) {
    for r in turn["recusadas"].as_array().into_iter().flatten() {
        let Some(name) = r.as_str() else { continue };
        if let Some(i) = tools
            .iter()
            .position(|t| t.rsplit("__").next().unwrap_or(t) == name)
        {
            tools.remove(i);
        }
        let line = said(name, &Value::Null);
        if let Some(i) = said_list.iter().position(|l| l.starts_with(&line)) {
            said_list.remove(i);
        }
    }
}

/// Os últimos passos do turno, para o pensamento ao vivo: a tela mostra poucos, e a lista que vai a
/// cada passo não cresce com o turno.
fn recent(said: &[String]) -> Vec<String> {
    said[said.len().saturating_sub(8)..].to_vec()
}

/// O passo como a linha do fim o conta: o verbo, e o singular e o plural do que ele fez.
fn words(tool: &str) -> (&'static str, &'static str, &'static str) {
    let canonical = match tool {
        "read_file" | "view_file" => "Read",
        "grep_search" => "Grep",
        "find_by_name" | "list_dir" => "Glob",
        "run_command" => "Bash",
        "search_web" => "WebSearch",
        "read_url_content" => "WebFetch",
        t if crate::agy::is_write_tool(t) => "Write",
        t => t,
    };
    match canonical.rsplit("__").next().unwrap_or(canonical) {
        "recall" | "entity" => ("lembrou", "", ""),
        "Read" => ("leu", "arquivo", "arquivos"),
        "Grep" => ("buscou", "vez no código", "vezes no código"),
        "Glob" => ("listou", "pasta", "pastas"),
        "Bash:pr" => ("conferiu", "PR", "PRs"),
        "Bash:issue" => ("leu", "issue", "issues"),
        "Bash" | "Bash:git" => ("leu", "trecho do histórico", "trechos do histórico"),
        "WebSearch" => ("buscou", "vez na web", "vezes na web"),
        "WebFetch" => ("leu", "página da web", "páginas da web"),
        "ler_slack" => ("leu", "fio no Slack", "fios no Slack"),
        "ler_cards" => ("leu", "card", "cards"),
        "propor_envio" => ("propôs", "mensagem", "mensagens"),
        "propor_card" => ("propôs", "card", "cards"),
        "mexer_no_card" => ("propôs mexer em", "card", "cards"),
        "propor_merge" => ("propôs", "merge", "merges"),
        "propor_versao" => ("pediu", "versão nova", "versões novas"),
        "comecar_trabalho" => ("subiu", "trabalho", "trabalhos"),
        "aprofundar" => ("iniciou", "pesquisa", "pesquisas"),
        "tarefa" => ("leu", "resultado", "resultados"),
        "abrir_analise" | "seguir_analise" => ("trabalhou em", "análise", "análises"),
        "Bash:cmd" => ("rodou", "comando", "comandos"),
        "Write" => ("escreveu", "arquivo", "arquivos"),
        "parar_tarefa" => ("parou", "tarefa", "tarefas"),
        "retirar_cartao" => ("tirou", "cartão", "cartões"),
        "guardar_na_memoria" => ("guardou", "fato", "fatos"),
        "dizer_ao_trabalho" => ("deixou", "mensagem", "mensagens"),
        "pensar_fundo" => ("pensou a fundo", "vez", "vezes"),
        "verificar" => ("rodou", "conferência", "conferências"),
        "agendar" => ("agendou", "ordem", "ordens"),
        "mudar_regra" => ("propôs", "mudança de regra", "mudanças de regra"),
        "agenda" => ("leu", "agenda", "agendas"),
        "cancelar_agendada" => ("cancelou", "ordem", "ordens"),
        _ => ("deu", "passo", "passos"),
    }
}

/// O passo que está rodando, como a linha ao vivo o diz: «leu 1 fio no Slack».
fn short(tool: &str) -> String {
    fold(&[tool.to_string()], &[], None)
}

/// Os passos de um turno numa linha, em palavras de trabalho: `lembrou 2 · leu 1 arquivo · 8,4 s ·
/// US$ 0,031`. O passo de um trabalhador (`steps`) toma o lugar da chamada que o pediu, com o tempo e
/// o custo dele, e o custo do fim é o do turno inteiro:
/// `lembrou 1 · pesquisei (48 s · US$ 0,41) · 55,1 s · US$ 0,444`.
pub fn fold(tools: &[String], steps: &[Value], done: Option<(f64, f64)>) -> String {
    let mut counts: Vec<((&str, &str, &str), usize)> = Vec::new();
    for t in tools {
        let w = words(t);
        // O passo do trabalhador (a pesquisa, a sessão) toma o lugar da chamada que o pediu.
        if (w.1 == "pesquisa" || w.1 == "análise") && !steps.is_empty() {
            continue;
        }
        match counts.iter_mut().find(|(n, _)| *n == w) {
            Some((_, k)) => *k += 1,
            None => counts.push((w, 1)),
        }
    }
    let mut parts: Vec<String> = counts
        .into_iter()
        .map(|((verb, one, many), k)| {
            format!("{verb} {k} {}", if k == 1 { one } else { many })
                .trim()
                .to_string()
        })
        .collect();
    // A análise na pasta tem a linha recolhida dela na conversa (assunto, tempo e custo): o fim do
    // turno não a repete.
    parts.extend(
        steps
            .iter()
            .filter(|s| s["t"] != "sessao")
            .map(research::label),
    );
    if let Some((secs, cost)) = done {
        parts.push(format!("{} s", comma(secs, 1)));
        parts.push(format!("US$ {}", comma(cost, 3)));
    }
    parts.join(" · ")
}

/// O «lembrou N» da linha do fim conta as lembranças que pesaram na resposta (o que ele abre na tela
/// de memória), e não as consultas: uma busca que trouxe três coisas é «lembrou 3», e os fatos que o
/// núcleo pôs no fim da mensagem contam mesmo sem consulta.
fn recalled(line: &str, n: usize) -> String {
    if n == 0 {
        return line.to_string();
    }
    let rest = line
        .split(" · ")
        .filter(|p| !p.is_empty() && !p.starts_with("lembrou "));
    std::iter::once(format!("lembrou {n}"))
        .chain(rest.map(String::from))
        .collect::<Vec<_>>()
        .join(" · ")
}

/// A linha dos passos com o trabalhador que está rodando no lugar da chamada que o pediu (a última),
/// o tempo desde que ele começou e o que ele já fez, em palavras:
/// `1 consulta à memória · leitura do Slack · 12 s · 3 leituras`. Sem chamada (a pesquisa no
/// painel): `lendo · 45 s · 12 leituras · 4 buscas no código`.
pub fn working(seen: &[String], progress: &Value, now: i64) -> String {
    let (current, before) = seen
        .split_last()
        .map_or(("lendo".to_string(), seen), |(c, b)| (short(c), b));
    let secs = (now - progress["since"].as_i64().unwrap_or(now)).max(0) / 1000;
    let tools: Vec<String> = progress["tools"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|t| t.as_str().map(String::from))
        .collect();
    let mut parts = vec![
        fold(before, &[], None),
        format!("{current} · {secs} s"),
        fold(&tools, &[], None),
    ];
    parts.retain(|p| !p.is_empty());
    parts.join(" · ")
}

/// Os registros `turn` e os passos de trabalhador (`fundo`) de hoje, do log do mês (e do anterior,
/// se o dia começou nele).
fn turns_today(cfg: &Config, now: i64) -> Res<Vec<Value>> {
    let start = time::day_start(now, cfg.tz_hours);
    let mut months = vec![
        time::date(start, 0)[..7].to_string(),
        time::date(now, 0)[..7].to_string(),
    ];
    months.dedup();
    let mut out = Vec::new();
    for m in months {
        let Ok(s) = std::fs::read_to_string(cfg.data_dir.join("log").join(format!("{m}.jsonl")))
        else {
            continue;
        };
        for line in s.lines().filter(|l| {
            l.contains("\"t\":\"turn\"")
                || l.contains("\"t\":\"fundo\"")
                || l.contains("\"t\":\"sessao\"")
                || l.contains("\"t\":\"trabalho\"")
        }) {
            if let Ok(v) = serde_json::from_str::<Value>(line)
                && v["at"].as_i64().is_some_and(|at| at >= start)
            {
                out.push(v);
            }
        }
    }
    Ok(out)
}

/// O custo de hoje: os turnos, os trabalhos e, à parte, o que as pesquisas e as análises gastaram.
pub fn cost_lines(records: &[Value], spent: f64) -> Vec<String> {
    let total: f64 = records.iter().filter_map(|t| t["cost"].as_f64()).sum();
    let (mut deep, mut deep_n, mut turns) = (0.0, 0, 0);
    let (mut sess, mut sess_n) = (0.0, 0);
    // O trabalho se registra a cada vez que o custo dele muda: somam-se as diferenças, e o último registro diz
    // se ainda é conta do leme (`cost.rs`).
    let mut jobs = 0.0;
    let mut about: BTreeMap<&str, (&str, bool)> = BTreeMap::new();
    let mut by: Vec<(String, f64, usize)> = Vec::new();
    for t in records {
        let ws = t["ws"].as_str().unwrap_or("?").to_string();
        let cost = t["cost"].as_f64().unwrap_or(0.0);
        let turn = usize::from(!["fundo", "sessao", "trabalho"].iter().any(|k| t["t"] == *k));
        turns += turn;
        if t["t"] == "trabalho" {
            jobs += cost;
            let id = t["tarefa"].as_str().unwrap_or_default();
            let ws = t["ws"].as_str().unwrap_or("?");
            about.insert(id, (ws, t["cerca"] == true));
        }
        if t["t"] == "fundo" {
            (deep, deep_n) = (deep + cost, deep_n + 1);
        }
        if t["t"] == "sessao" {
            (sess, sess_n) = (sess + cost, sess_n + 1);
        }
        match by.iter_mut().find(|(w, _, _)| *w == ws) {
            Some((_, c, n)) => (*c, *n) = (*c + cost, *n + turn),
            None => by.push((ws, cost, turn)),
        }
    }
    by.sort_by(|a, b| b.1.total_cmp(&a.1));
    let near = |yes: bool| if yes { "cerca de " } else { "" };
    let some = about.values().any(|a| a.1);
    let mut out = vec![
        format!("nesta conversa: US$ {}", comma(spent, 3)),
        format!(
            "hoje: {}US$ {} em {}",
            near(some),
            comma(total, 3),
            plural(turns, "turno")
        ),
    ];
    out.extend(by.into_iter().map(|(ws, c, n)| {
        let near = near(about.values().any(|a| a.1 && a.0 == ws));
        format!("  {ws}: {near}US$ {} · {}", comma(c, 3), plural(n, "turno"))
    }));
    if !about.is_empty() {
        out.push(format!(
            "  dos quais em trabalhos: {}US$ {} · {}",
            near(some),
            comma(jobs, 3),
            plural(about.len(), "trabalho")
        ));
    }
    if deep_n > 0 {
        out.push(format!(
            "  dos quais em pesquisas: US$ {} · {}",
            comma(deep, 3),
            plural(deep_n, "pesquisa")
        ));
    }
    if sess_n > 0 {
        out.push(format!(
            "  dos quais em análises nas pastas: US$ {} · {}",
            comma(sess, 3),
            plural(sess_n, "pedido")
        ));
    }
    out
}

/// Hoje, sem token: os turnos de cada frente e os eventos do dia.
pub fn today_lines(c: &Connection, cfg: &Config, now: i64) -> Res<Vec<String>> {
    let start = time::day_start(now, cfg.tz_hours);
    let mut out = vec![format!("hoje · {}", time::date(now, cfg.tz_hours))];
    let mut st = c.prepare_cached(
        "SELECT ws, count(*), max(at) FROM round WHERE origin = 'leme' AND at >= ?1 GROUP BY ws ORDER BY 3 DESC",
    )?;
    for row in st.query_map(params![start], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, i64>(1)?,
            r.get::<_, i64>(2)?,
        ))
    })? {
        let (ws, n, last) = row?;
        let hhmm = &time::minute(last, cfg.tz_hours)[11..];
        out.push(format!(
            "  {ws} · {} · último às {hhmm}",
            plural(n as usize, "turno")
        ));
    }
    let mut st = c.prepare_cached(
        "SELECT kind, count(*) FROM event WHERE at >= ?1 GROUP BY kind ORDER BY 2 DESC",
    )?;
    let events: Vec<String> = st
        .query_map(params![start], |r| {
            Ok(format!(
                "{} {}",
                r.get::<_, String>(0)?,
                r.get::<_, i64>(1)?
            ))
        })?
        .collect::<Result<_, _>>()?;
    if !events.is_empty() {
        out.push(format!("  eventos: {}", events.join(" · ")));
    }
    if out.len() == 1 {
        out.push("  nada ainda".into());
    }
    Ok(out)
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::fronts::tests::config;
    use std::sync::mpsc::channel;

    impl Chat<'_> {
        /// Uma linha, como `handle`, e espera os turnos que ela começou terminarem.
        pub fn say(&mut self, line: &str) -> Res<bool> {
            let quit = self.handle(line)?;
            self.settle()?;
            Ok(quit)
        }
    }

    /// O que foi à tela, sem os `Busy`.
    pub fn unbusy(rx: &Receiver<Out>) -> Vec<Out> {
        rx.try_iter()
            .filter(|o| !matches!(o, Out::Busy { .. } | Out::Answers { .. }))
            .collect()
    }

    /// O nome da variante de cada `Out`, na ordem, sem os `Busy` nem os `Answers`.
    pub fn kinds(outs: &[Out]) -> Vec<String> {
        outs.iter()
            .map(|o| {
                serde_json::to_value(o).unwrap()["t"]
                    .as_str()
                    .unwrap()
                    .to_string()
            })
            .filter(|t| t != "busy" && t != "answers")
            .collect()
    }

    /// As rodadas da conversa, da mais velha à mais nova: a frente de cada uma (`None`: sem frente).
    fn round_fronts(cfg: &Config) -> Vec<Option<String>> {
        let c = db::open(&cfg.db_path()).unwrap();
        c.prepare("SELECT ws FROM round WHERE origin = 'leme' ORDER BY at, id")
            .unwrap()
            .query_map([], |r| r.get(0))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap()
    }

    /// O `/mover` age pelo id da rodada, nunca pelo texto: a mensagem repetida deixa a rodada antiga
    /// onde estava, e a correção sobrevive ao `leme rebuild` (vai ao log).
    #[test]
    fn a_move_unlearns_that_round_by_id_and_survives_a_rebuild() {
        brain::tests::use_fake_claude();
        let cfg = thread_config("mover-id");
        let (tx, _rx) = channel();
        let mut r = Chat::new(&cfg, db::open(&cfg.db_path()).unwrap(), tx);
        let msg = "a tabela_pedidos duplicou de novo";
        r.say(msg).unwrap();
        r.say(msg).unwrap();
        r.say("/mover loja").unwrap();
        let want = [Some("geral".to_string()), None, Some("loja".into())];
        assert_eq!(round_fronts(&cfg), want);
        drop(r);
        db::rebuild(&cfg.db_path(), &cfg.data_dir.join("log"), &cfg.extractor).unwrap();
        assert_eq!(round_fronts(&cfg), want);
        let _ = std::fs::remove_dir_all(&cfg.data_dir);
    }

    /// `/mover` com o turno ainda rodando: ele não tem rodada, e a grava sem a frente errada.
    #[test]
    fn a_move_while_the_turn_runs_records_it_in_no_wrong_front() {
        brain::tests::use_fake_claude();
        let cfg = thread_config("mover-rodando");
        let (tx, _rx) = channel();
        let mut r = Chat::new(&cfg, db::open(&cfg.db_path()).unwrap(), tx);
        r.handle("a tabela_pedidos duplicou de novo").unwrap();
        r.handle("/mover loja").unwrap();
        r.settle().unwrap();
        let mut got = round_fronts(&cfg);
        got.sort();
        assert_eq!(got, [None, Some("loja".to_string())]);
        assert!(r.unlearn.is_empty());
        let _ = std::fs::remove_dir_all(&cfg.data_dir);
    }

    /// A análise recusada não é uma análise aberta: o pedido espera quem a resposta pergunta.
    #[test]
    fn a_refused_analysis_leaves_the_request_waiting() {
        let turn = |refused: Value| {
            let mut out = TurnOut {
                text: "Não comecei.\n\nEm qual repositório?".into(),
                tools: vec!["mcp__leme__abrir_analise".into()],
                ..TurnOut::default()
            };
            let mut lines = vec![said("abrir_analise", &json!({"repositorio": "acme/loja"}))];
            discount_refused(&mut out.tools, &mut lines, &json!({"recusadas": refused}));
            (out, lines)
        };
        let (out, lines) = turn(json!(["abrir_analise"]));
        assert_eq!(
            fate_of(&out, false, false),
            (requests::WAITS, "Em qual repositório?")
        );
        assert!(lines.is_empty(), "{lines:?}");
        let (out, _) = turn(json!([]));
        assert_eq!(fate_of(&out, false, false).0, "trabalho");
        assert_eq!(fate_of(&out, true, false).0, "cartao");
    }

    /// O pedido espera o operador também quando a pergunta não é a última frase, e quando o núcleo não
    /// deixou passá-lo a um trabalho.
    #[test]
    fn a_question_before_the_end_and_a_refused_relay_wait_for_the_operator() {
        let said = |text: &str| TurnOut {
            text: text.into(),
            ..TurnOut::default()
        };
        let choice = said("As opções:\n\nQual das duas eu coloco? O prazo é o de entrega.");
        assert_eq!(
            fate_of(&choice, false, false),
            (requests::WAITS, "Qual das duas eu coloco?")
        );
        let stuck = said("Não consegui passar isso ao trabalho.\n\nO export ficou pronto.");
        assert_eq!(
            fate_of(&stuck, false, true),
            (requests::WAITS, "Não consegui passar isso ao trabalho.")
        );
        assert_eq!(fate_of(&stuck, false, false).0, "respondido");
    }

    #[test]
    fn a_refused_card_is_not_counted_as_proposed() {
        let mut tools = ["mcp__leme__propor_card", "Read", "mcp__leme__propor_card"]
            .map(String::from)
            .to_vec();
        let mut said_list = vec!["propôs um card".to_string(), "propôs um card".into()];
        discount_refused(
            &mut tools,
            &mut said_list,
            &json!({"recusadas": ["propor_card"]}),
        );
        assert_eq!(fold(&tools, &[], None), "leu 1 arquivo · propôs 1 card");
        assert_eq!(said_list, ["propôs um card"]);
    }

    #[test]
    fn folds_tools_and_counts_cost() {
        let tools = [
            "mcp__leme__entity",
            "mcp__leme__recall",
            "mcp__leme__recall",
        ]
        .map(String::from);
        assert_eq!(
            fold(&tools, &[], Some((8.44, 0.0312))),
            "lembrou 3 · 8,4 s · US$ 0,031"
        );
        // O «lembrou N» do fim conta as lembranças da resposta, e entra sem consulta (os fatos do fim
        // da mensagem); sem lembrança, a linha fica como está.
        assert_eq!(recalled("lembrou 3 · 8,4 s", 5), "lembrou 5 · 8,4 s");
        assert_eq!(
            recalled("leu 1 arquivo · 2,0 s", 2),
            "lembrou 2 · leu 1 arquivo · 2,0 s"
        );
        assert_eq!(recalled("", 1), "lembrou 1");
        assert_eq!(recalled("lembrou 1 · 2,0 s", 0), "lembrou 1 · 2,0 s");
        let read = ["Read", "Grep", "Read", "mcp__leme__ler_slack", "Mistério"].map(String::from);
        assert_eq!(
            fold(&read, &[], None),
            "leu 2 arquivos · buscou 1 vez no código · leu 1 fio no Slack · deu 1 passo"
        );
        // O comando conta pelo que leu: o PR é um PR, o resto é histórico.
        let pr = json!({"command": "gh pr view 12 -R acme/loja --json state"});
        let log = json!({"command": "git -C /src/loja log --oneline -5"});
        let file = json!({"file_path": "/src/loja/src/importacao.rs"});
        let cmds = [key("Bash", &pr), key("Bash", &log), key("Bash", &pr)];
        assert_eq!(
            fold(&cmds, &[], None),
            "conferiu 2 PRs · leu 1 trecho do histórico"
        );
        assert_eq!(said("Bash", &pr), "conferiu acme/loja#12");
        assert_eq!(said("Read", &file), "leu src/importacao.rs");
        assert_eq!(
            said("mcp__leme__recall", &json!({"texto": "importação em lote"})),
            "consultou a memória «importação em lote»"
        );
        assert_eq!(
            said("Bash", &json!({"command": "ls; rm x"})),
            "leu o histórico"
        );
        let deep = [
            "mcp__leme__recall".to_string(),
            "mcp__leme__aprofundar".into(),
        ];
        let step =
            json!({"t": "fundo", "model": "opus", "secs": 47.6, "cost": 0.4123, "capped": true});
        assert_eq!(
            fold(&deep, std::slice::from_ref(&step), Some((55.1, 0.444))),
            "lembrou 1 · pesquisei (48 s · US$ 0,41 · parou no teto) · 55,1 s · US$ 0,444"
        );
        let d = Deep::of(&step);
        assert!(d.model == "opus" && d.capped && !d.stopped && (d.cost - 0.4123).abs() < 1e-9);
        let turns = [
            json!({"ws": "pedidos", "cost": 0.03}),
            json!({"ws": "geral", "cost": 0.01}),
            json!({"ws": "pedidos", "cost": 0.02}),
            json!({"t": "fundo", "ws": "pedidos", "cost": 0.4}),
        ];
        assert_eq!(
            cost_lines(&turns, 0.45),
            [
                "nesta conversa: US$ 0,450",
                "hoje: US$ 0,460 em 3 turnos",
                "  pedidos: US$ 0,450 · 2 turnos",
                "  geral: US$ 0,010 · 1 turno",
                "  dos quais em pesquisas: US$ 0,400 · 1 pesquisa"
            ]
        );
        // O trabalho soma as diferenças e não conta como turno; enquanto é conta do leme, é «cerca de».
        let turns = [
            json!({"ws": "pedidos", "cost": 0.05}),
            json!({"t": "trabalho", "ws": "pedidos", "tarefa": "trabalho:a", "cost": 1.0, "cerca": true}),
            json!({"t": "trabalho", "ws": "fretes", "tarefa": "trabalho:b", "cost": 2.0, "cerca": true}),
            json!({"t": "trabalho", "ws": "fretes", "tarefa": "trabalho:b", "cost": 0.5, "cerca": false}),
        ];
        assert_eq!(
            cost_lines(&turns, 0.05),
            [
                "nesta conversa: US$ 0,050",
                "hoje: cerca de US$ 3,550 em 1 turno",
                "  fretes: US$ 2,500 · 0 turnos",
                "  pedidos: cerca de US$ 1,050 · 1 turno",
                "  dos quais em trabalhos: cerca de US$ 3,500 · 2 trabalhos"
            ]
        );
        // A análise na pasta: o passo dela toma o lugar da chamada e não vira bloco de pesquisa; a linha
        // do fim não a repete (a caixa dela na conversa já diz o assunto, o tempo e o custo); no
        // `/custo`, ela conta à parte, sem contar como turno.
        let asked = [
            "mcp__leme__recall".to_string(),
            key(
                "mcp__leme__abrir_analise",
                &json!({"repositorio": "acme/relatorios"}),
            ),
        ];
        let step = json!({"t": "sessao", "repo": "relatorios", "secs": 190.0, "cost": 0.853});
        assert_eq!(
            fold(&asked, std::slice::from_ref(&step), Some((201.0, 0.9))),
            "lembrou 1 · 201,0 s · US$ 0,900"
        );
        assert_eq!(
            fold(&asked, &[], None),
            "lembrou 1 · trabalhou em 1 análise"
        );
        assert_eq!(
            said(
                "mcp__leme__abrir_analise",
                &json!({"repositorio": "acme/relatorios"})
            ),
            "trabalhou numa análise no relatorios"
        );
        let turns = [
            json!({"ws": "pedidos", "cost": 0.05}),
            json!({"t": "sessao", "ws": "pedidos", "cost": 0.85}),
        ];
        assert_eq!(
            cost_lines(&turns, 0.9),
            [
                "nesta conversa: US$ 0,900",
                "hoje: US$ 0,900 em 1 turno",
                "  pedidos: US$ 0,900 · 1 turno",
                "  dos quais em análises nas pastas: US$ 0,850 · 1 pedido"
            ]
        );
    }

    /// Uma conversa com o `claude` falso: rota, L1 só na primeira mensagem, rodada gravada com a
    /// frente, registro de custo no log, o marcador de rota errada reenviando para a outra frente, e
    /// o que sai para a tela, na ordem.
    #[test]
    fn a_message_goes_through_route_brain_and_ledger() {
        let cfg = config("chat");
        brain::tests::use_fake_claude();
        cfg.ensure_data_dir().unwrap();
        std::fs::write(
            fronts::cards_dir(&cfg).join("pedidos.md"),
            "# Pedidos\n\nA tabela_pedidos duplica.\n",
        )
        .unwrap();
        let c = db::open(&cfg.db_path()).unwrap();
        let (tx, rx) = channel();
        let mut r = Chat::new(&cfg, c, tx);
        r.say("a tabela_pedidos duplicou?").unwrap();
        let outs = unbusy(&rx);
        assert_eq!(
            kinds(&outs),
            ["mine", "route", "front", "steps", "text", "done"]
        );
        assert_eq!(
            outs[1],
            Out::Route {
                ws: "geral".into(),
                why: "continua".into(),
                // A conversa de sempre não se anuncia.
                line: String::new(),
                back: None,
            }
        );
        assert_eq!(
            outs[3],
            Out::Steps {
                ws: "geral".into(),
                tools: vec!["consultou a memória".into()],
                line: "lembrou 1".into()
            }
        );
        assert!(
            matches!(&outs[5], Out::Done { line, contaminated: false, error: None, .. } if line.starts_with("lembrou 1 · ")),
            "{:?}",
            outs[5]
        );
        // Nada injetado antes da mensagem: o contexto é o da sessão.
        assert!(
            r.last_prompt.starts_with("a tabela_pedidos duplicou?\n\n"),
            "{}",
            r.last_prompt
        );
        r.say("e agora?").unwrap();
        assert!(
            r.last_prompt.starts_with("e agora?"),
            "nada antes da mensagem: {}",
            r.last_prompt
        );
        let rows: Vec<(String, String, String)> =
            r.c.prepare("SELECT ws, origin, text FROM round ORDER BY at")
                .unwrap()
                .query_map([], |x| Ok((x.get(0)?, x.get(1)?, x.get(2)?)))
                .unwrap()
                .map(Result::unwrap)
                .collect();
        assert_eq!(rows.len(), 2);
        assert_eq!((rows[0].0.as_str(), rows[0].1.as_str()), ("geral", "leme"));
        assert_eq!(rows[0].2, "a tabela_pedidos duplicou?\n\nresposta 1");
        let turns = turns_today(&cfg, time::now_ms()).unwrap();
        assert_eq!(turns.len(), 2);
        assert_eq!(turns[0]["read"], 6000);
        // O segundo turno do mesmo cérebro registra o custo dele, não o do processo inteiro.
        assert_eq!(
            (turns[1]["cost"].as_f64(), turns[1]["total"].as_f64()),
            (Some(0.01), Some(0.02))
        );
        assert!(
            today_lines(&r.c, &cfg, time::now_ms()).unwrap()[1].starts_with("  geral · 2 turnos")
        );
        // `/fundo` manda a pergunta com a ordem de aprofundar, só nessa mensagem; o falso não
        // aprofunda, e a conversa avisa.
        let _ = rx.try_iter().count();
        r.say("/fundo por que a tabela_pedidos duplica?").unwrap();
        assert!(
            r.last_prompt
                .starts_with(&format!("por que a tabela_pedidos duplica?\n\n{FUNDO}\n\n")),
            "{}",
            r.last_prompt
        );
        assert!(rx.try_iter().any(
            |o| matches!(&o, Out::Note { text, .. } if text.contains("a pesquisa não começou"))
        ));
        r.say("e agora?").unwrap();
        assert!(!r.last_prompt.contains(FUNDO), "{}", r.last_prompt);
        // Um evento gravado por outro (o vigia) vira uma linha, uma vez.
        let mut seen = 0;
        r.c.execute(
            "INSERT INTO event(id, at, ws, kind, ref) VALUES(7, ?1, 'pedidos', 'resumo', 'acme/loja#12')",
            [time::now_ms()],
        )
        .unwrap();
        let _ = rx.try_iter().count();
        r.new_events(&mut seen).unwrap();
        r.new_events(&mut seen).unwrap();
        let events: Vec<Out> = rx.try_iter().collect();
        assert_eq!(events.len(), 1);
        assert!(
            matches!(&events[0], Out::Event { id: 7, line, .. } if line.ends_with(" · pedidos · resumo acme/loja#12")),
            "{:?}",
            events[0]
        );
        r.pool.shutdown();
        let _ = std::fs::remove_dir_all(&cfg.data_dir);
    }

    /// O roteiro do operador: pede um trabalho numa pasta fechada, e ele começa pelo Enter do cartão de
    /// liberar, ou, liberada por fora, quando o modelo entende que a mensagem diz isso. O núcleo não
    /// começa nada sozinho: só lembra ao modelo o pedido que espera.
    #[test]
    fn a_held_order_starts_by_the_card_or_by_the_model_never_by_itself() {
        brain::tests::use_fake_claude();
        for by_card in [Some(Choice::Approve), Some(Choice::Once), None] {
            let mut cfg = config(&format!("libera-{by_card:?}"));
            cfg.claude_dir = cfg.data_dir.join("conta");
            std::fs::create_dir_all(&cfg.claude_dir).unwrap();
            let repo = cfg.data_dir.join("loja");
            std::fs::create_dir_all(repo.join(".git")).unwrap();
            std::fs::write(repo.join("fechada"), "").unwrap();
            cfg.repos = vec![("acme/loja".into(), repo.clone())];
            cfg.ensure_data_dir().unwrap();
            std::fs::create_dir_all(cfg.data_dir.join("run")).unwrap();
            let (tx, rx) = channel();
            let mut r = Chat::new(&cfg, db::open(&cfg.db_path()).unwrap(), tx);
            actions::open_turn(&cfg, "geral", "otimiza a animação de carregamento da loja")
                .unwrap();
            let msg = json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": {
                "name": "comecar_trabalho", "arguments": {"repo": "loja", "nome": "animação",
                "briefing": "y", "ordem": "otimiza a animação", "motivo": "z"}}});
            let made = crate::mcp::handle(&cfg, &msg).unwrap();
            let made = made["result"]["content"][0]["text"].as_str().unwrap();
            assert!(
                made.contains("ainda não está liberada. Proposta 2"),
                "{made}"
            );
            actions::close_turn(&cfg);
            r.pending = vec![2];
            r.show(2).unwrap();
            let warn = rx.try_iter().find_map(|o| match o {
                Out::Proposal { warn, .. } => warn,
                _ => None,
            });
            assert!(
                warn.as_deref()
                    .is_some_and(|w| w.starts_with("Liberar deixa o leme trabalhar em ")),
                "{warn:?}"
            );
            assert!(!crate::trust::trusted(&cfg, &repo), "nada sozinho");
            if let Some(choice) = by_card {
                r.input(In::Decide {
                    id: 2,
                    choice,
                    text: None,
                    enter: None,
                })
                .unwrap();
            } else {
                crate::trust::grant(&cfg, &repo).unwrap();
                // Com a pasta já aberta, nenhuma mensagem começa o trabalho antes de o modelo a ler.
                for said in [
                    "esquece aquele trabalho da loja",
                    "qual a previsão do tempo?",
                    "não sei como libero",
                ] {
                    r.say(said).unwrap();
                    assert!(
                        r.last_prompt.contains("2 («animação» no loja)"),
                        "{}",
                        r.last_prompt
                    );
                    assert!(!repo.join("args-bg.txt").exists(), "«{said}»");
                }
                assert_eq!(r.pending, [2]);
                actions::open_turn(&cfg, "geral", "pronto").unwrap();
                let mut msg = msg.clone();
                msg["params"]["arguments"]["ordem"] = "pronto".into();
                let made = crate::mcp::handle(&cfg, &msg).unwrap();
                let made = made["result"]["content"][0]["text"].as_str().unwrap();
                assert!(
                    made.starts_with("comecei «animação» no acme/loja; ele aparece na barra. "),
                    "{made}"
                );
                actions::close_turn(&cfg);
                let _ = rx.try_iter().count();
                r.settled().unwrap();
                assert!(rx.try_iter().any(|o| matches!(o,
                    Out::Decided { id: 2, status, line, .. }
                        if status == "retirada" && line == "o pedido seguiu pela sua mensagem")));
                assert!(r.pending.is_empty() && order::reminder(&r.c, "geral").unwrap().is_empty());
                r.pool.shutdown();
                let _ = std::fs::remove_dir_all(&cfg.data_dir);
                continue;
            }
            r.settle().unwrap();
            let line = rx.try_iter().find_map(|o| match o {
                Out::Decided { status, line, .. } if status == "feita" => Some(line),
                _ => None,
            });
            let once = by_card == Some(Choice::Once);
            let only = match once {
                true => "; a pasta foi liberada só para ele",
                false => "",
            };
            assert_eq!(
                line,
                Some(format!(
                    "✓ comecei «animação» no acme/loja; ele aparece na barra{only}"
                ))
            );
            assert!(crate::trust::trusted(&cfg, &repo));
            assert!(order::reminder(&r.c, "geral").unwrap().is_empty());
            assert!(r.pending.is_empty());
            if once {
                // A pasta é do trabalho deste cartão. Outro nela pede o cartão dele, e nada começa, nem
                // por um cartão de trabalho que já esperava.
                assert_eq!(tasks::all(&cfg)[0].liberou, Some(2));
                let args = actions::get(&r.c, 2).unwrap().args;
                let e = agents::launch(&cfg, &args).unwrap_err();
                assert!(e.is::<agents::Untrusted>(), "{e}");
                let mut msg = msg.clone();
                msg["params"]["arguments"]["nome"] = "frete".into();
                actions::open_turn(&cfg, "geral", "otimiza a animação do frete").unwrap();
                let made = crate::mcp::handle(&cfg, &msg).unwrap();
                let made = made["result"]["content"][0]["text"].as_str().unwrap();
                assert!(made.contains("ainda não está liberada"), "{made}");
                actions::close_turn(&cfg);
                let tried = std::fs::read_to_string(repo.join("args-bg.txt")).unwrap();
                assert_eq!(tried.lines().count(), 1, "{tried}");
            }
            r.pool.shutdown();
            let _ = std::fs::remove_dir_all(&cfg.data_dir);
        }
    }

    /// T3: o merge só nasce com a ordem do operador, e o cartão só aprova com o nome digitado. Enter
    /// sozinho, o nome errado e o `e` deixam o cartão esperando; o nome certo, digitado na linha ou
    /// mandado pelo id (o caminho do app), mergeia o head que o operador viu.
    #[test]
    fn a_t3_card_needs_the_target_name_typed() {
        crate::merge::tests::use_fake_gh();
        let cfg = config("t3");
        cfg.ensure_data_dir().unwrap();
        std::fs::create_dir_all(cfg.data_dir.join("run")).unwrap();
        let (tx, rx) = channel();
        let mut r = Chat::new(&cfg, db::open(&cfg.db_path()).unwrap(), tx);
        let call = |pr: &str, ordem: &str| {
            let msg = json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": {
                "name": "propor_merge", "arguments": {"pr": pr, "ordem": ordem, "motivo": "CI verde"}}});
            let r = crate::mcp::handle(&cfg, &msg).unwrap();
            r["result"]["content"][0]["text"]
                .as_str()
                .unwrap()
                .to_string()
        };
        actions::open_turn(&cfg, "pedidos", "pode mergear o acme/loja#12 agora").unwrap();
        let refused = call("acme/loja#12", "");
        assert!(
            refused.contains("merge é T3: só com a ordem explícita"),
            "{refused}"
        );
        let made = call("acme/loja#12", "pode mergear o acme/loja#12");
        assert!(
            made.starts_with("Proposta 1 criada.") && made.contains("digita acme/loja#12"),
            "{made}"
        );
        actions::close_turn(&cfg);
        let p = actions::get(&r.c, 1).unwrap();
        assert_eq!(actions::target(&p), "acme/loja#12 · head abc1234");
        assert_eq!(
            actions::card_lines(&p).last().unwrap(),
            "digite acme/loja#12 e Enter para aprovar · x recusa"
        );
        read(&mut r, 1);
        r.show(1).unwrap();
        assert!(
            matches!(rx.try_iter().last(), Some(Out::Proposal { confirm: Some(c), .. }) if c == "acme/loja#12")
        );

        r.guard = None;
        r.handle("").unwrap();
        r.input(In::Decide {
            id: 1,
            choice: Choice::Approve,
            text: Some("acme/loja#21".into()),
            enter: None,
        })
        .unwrap();
        r.input(In::Decide {
            id: 1,
            choice: Choice::Edit,
            text: Some("outro".into()),
            enter: None,
        })
        .ok();
        assert_eq!(r.pending, [1], "sem o nome certo, continua esperando");
        assert_eq!(actions::get(&r.c, 1).unwrap().status, "pendente");
        let warns: Vec<String> = rx
            .try_iter()
            .filter_map(|o| match o {
                Out::Note {
                    level: Level::Warn,
                    text,
                    ..
                } => Some(text),
                _ => None,
            })
            .collect();
        assert_eq!(
            warns,
            [
                "para aprovar, digite o nome do alvo: acme/loja#12",
                "para aprovar, digite o nome do alvo: acme/loja#12"
            ]
        );
        assert!(!cfg.data_dir.join("run/gh-merge.txt").exists());

        // A recusa redesenhou o cartão: ele o lê antes de digitar.
        r.guard = None;
        r.say("acme/loja#12").unwrap();
        assert!(r.pending.is_empty());
        assert_eq!(actions::get(&r.c, 1).unwrap().status, "feita");
        let line = rx.try_iter().find_map(|o| match o {
            Out::Decided { line, .. } => Some(line),
            _ => None,
        });
        assert_eq!(line.as_deref(), Some("✓ acme/loja#12 mergeado"));
        let _ = std::fs::remove_dir_all(&cfg.data_dir);
    }

    /// O `regras.toml` que quebra com o leme aberto: a conversa avisa uma vez. E o `e` no cartão de uma
    /// regra diz na hora que ele não se edita, antes de o operador escrever.
    #[test]
    fn a_broken_rules_file_is_said_once_and_a_rule_card_is_not_edited() {
        let cfg = config("regras-aviso");
        cfg.ensure_data_dir().unwrap();
        std::fs::create_dir_all(&cfg.conf_dir).unwrap();
        let (tx, rx) = channel();
        let mut r = Chat::new(&cfg, db::open(&cfg.db_path()).unwrap(), tx);
        let warned = || {
            rx.try_iter()
                .filter(|o| {
                    matches!(
                        o,
                        Out::Note {
                            level: Level::Warn,
                            ..
                        }
                    )
                })
                .count()
        };
        r.rules_panel();
        assert_eq!(warned(), 0);
        std::fs::write(cfg.conf_dir.join("regras.toml"), "[regras").unwrap();
        r.rules_panel();
        r.rules_panel();
        assert_eq!(warned(), 1);
        std::fs::write(cfg.conf_dir.join("regras.toml"), "").unwrap();
        r.rules_panel();

        actions::open_turn(&cfg, "geral", "usa opus").unwrap();
        let opus = RuleChange {
            id: "implementar".into(),
            model: Some("opus".into()),
            ..Default::default()
        };
        let args = crate::rules::proposal(&cfg, &opus).unwrap();
        let id = actions::propose(&r.c, &cfg, "regra", &args, "x", false).unwrap();
        actions::close_turn(&cfg);
        read(&mut r, id);
        assert_eq!(warned(), 0);
        r.say("e").unwrap();
        assert!(warned() == 1 && r.editing.is_none());
        let _ = std::fs::remove_dir_all(&cfg.data_dir);
    }

    /// O cartão: a próxima linha decide. `e` edita e mostra de novo; Enter envia pelo trabalhador
    /// (o falso), com o texto editado; `x` recusa; um comando no meio deixa o cartão esperando. Pelo
    /// id (o caminho do app), `edit` com o texto troca direto e `approve` envia.
    #[test]
    fn a_card_is_decided_by_the_next_line_or_by_id() {
        brain::tests::use_fake_claude();
        let cfg = config("cartao");
        cfg.ensure_data_dir().unwrap();
        let (tx, rx) = channel();
        let mut r = Chat::new(&cfg, db::open(&cfg.db_path()).unwrap(), tx);
        let propose = |text: &str| {
            actions::open_turn(&cfg, "geral", "avisa o time").unwrap();
            let id = actions::propose(
                &r.c,
                &cfg,
                "envio",
                &json!({"canal": "C1", "texto": text}),
                "avisar",
                true,
            )
            .unwrap();
            actions::close_turn(&cfg);
            id
        };
        let (a, b, c, d) = (
            propose("oi"),
            propose("dois"),
            propose("três"),
            propose("quatro"),
        );
        read(&mut r, a);
        r.say("e").unwrap();
        r.say("oi, time").unwrap();
        assert_eq!(r.pending, [a], "editado, pede o Enter de novo");
        let shown: Vec<Out> = rx.try_iter().collect();
        assert!(
            matches!(shown.last(), Some(Out::Proposal { id, text, needs_enter: true, .. }) if *id == a && text == "oi, time"),
            "{shown:?}"
        );
        r.guard = None;
        r.say("").unwrap();
        assert_eq!(actions::get(&r.c, a).unwrap().status, "feita");
        let texts: Vec<Value> = slack::tests::rules(&cfg)
            .into_iter()
            .filter_map(|r| r.get("entrada").cloned())
            .collect();
        assert_eq!(
            texts[0]["message"], "oi, time",
            "o portão recebe o texto editado"
        );
        read(&mut r, b);
        r.say("x").unwrap();
        assert_eq!(actions::get(&r.c, b).unwrap().status, "recusada");
        read(&mut r, c);
        r.say("/custo").unwrap();
        assert_eq!(actions::get(&r.c, c).unwrap().status, "pendente");
        assert_eq!(r.pending, [c]);
        let _ = rx.try_iter().count();

        read(&mut r, d);
        let _ = rx.try_iter().count();
        let edit = In::Decide {
            id: d,
            choice: Choice::Edit,
            text: Some("quatro, editado".into()),
            enter: None,
        };
        r.input(edit).unwrap();
        r.input(In::Decide {
            id: b,
            choice: Choice::Approve,
            text: None,
            enter: None,
        })
        .unwrap();
        assert_eq!(
            actions::get(&r.c, b).unwrap().status,
            "recusada",
            "só a pendente aqui"
        );
        r.input(In::Decide {
            id: d,
            choice: Choice::Approve,
            text: None,
            enter: None,
        })
        .unwrap();
        // O envio roda na thread dele; a resposta chega como `decided`.
        r.settle().unwrap();
        let p = actions::get(&r.c, d).unwrap();
        assert_eq!(
            (p.status.as_str(), p.args["texto"].as_str()),
            ("feita", Some("quatro, editado"))
        );
        let outs: Vec<Out> = rx.try_iter().collect();
        // A segunda aprovação do cartão já recusado não diz nada; o cartão aprovado roda («executando»,
        // e a escrita passou pelo portão), volta «feita» com o link e a conferência chega atrás. O que
        // ainda espera (o terceiro) volta para perto antes de a ação subir.
        assert_eq!(
            kinds(&outs),
            [
                "proposal", "proposal", "running", "running", "decided", "checked"
            ]
        );
        assert!(
            matches!(&outs[4], Out::Decided { status, line, link: Some(l), .. }
                if status == "feita" && line.starts_with("✓ mensagem enviada") && l.url == "https://x/p1"),
            "{:?}",
            outs[4]
        );
        assert!(matches!(&outs[2], Out::Running { cancel: true, .. }));
        assert!(matches!(&outs[3], Out::Running { cancel: false, .. }));
        let _ = std::fs::remove_dir_all(&cfg.data_dir);
    }

    /// O cartão chega à tela e o operador o lê: o intervalo em que uma tecla não vale já passou.
    fn read(r: &mut Chat, id: i64) {
        r.wait(id).unwrap();
        r.guard = None;
    }

    /// O que a tela vê de uma ação que roda, na ordem, até `n` mensagens ou o prazo.
    fn watch_outs(rx: &Receiver<Out>, until: impl Fn(&Out) -> bool) -> Vec<Out> {
        let mut got = Vec::new();
        let end = Instant::now() + Duration::from_secs(8);
        while Instant::now() < end {
            if let Ok(o) = rx.recv_timeout(Duration::from_millis(100)) {
                let stop = until(&o);
                got.push(o);
                if stop {
                    break;
                }
            }
        }
        got
    }

    /// Um núcleo com um card pendente de texto `text`.
    fn card_ready(name: &str, texts: &[&str]) -> (Config, Vec<i64>) {
        brain::tests::use_fake_claude();
        let cfg = cards::tests::with_connector(name);
        cfg.ensure_data_dir().unwrap();
        let c = db::open(&cfg.db_path()).unwrap();
        let ids = texts
            .iter()
            .map(|t| {
                cards::tests::proposed(
                    &cfg,
                    &c,
                    json!({"quadro": "acme-loja", "texto": t, "motivo": "a dedup foi para acme-loja"}),
                )
                .id
            })
            .collect();
        (cfg, ids)
    }

    /// Aprovado, o cartão roda à vista: «executando», o «feito» com o link assim que a escrita volta,
    /// a conferência atrás. O segundo clique e o segundo Enter não fazem nada, e o Enter da caixa vazia
    /// logo depois de decidir não aprova a próxima proposta.
    #[test]
    fn an_approved_action_runs_in_view_and_a_second_enter_does_nothing() {
        let (cfg, ids) = card_ready(
            "acao-rodando",
            &["Dedup em lote\n\nUm.", "Outro card\n\nDois."],
        );
        let (tx, rx) = channel();
        let mut r = Chat::new(&cfg, db::open(&cfg.db_path()).unwrap(), tx);
        read(&mut r, ids[0]);
        // O segundo chega e não toma as teclas: o Enter só traz de volta o primeiro, e o seguinte o decide.
        read(&mut r, ids[1]);
        r.handle("").unwrap();
        r.guard = None;
        let _ = rx.try_iter().count();
        r.handle("").unwrap();
        r.handle("").unwrap(); // o mesmo gesto: não decide o segundo
        r.input(In::Decide {
            id: ids[0],
            choice: Choice::Approve,
            text: None,
            enter: None,
        })
        .unwrap(); // o segundo clique
        r.settle().unwrap();
        assert_eq!(r.pending, [ids[1]], "a próxima continua esperando");
        assert_eq!(actions::get(&r.c, ids[1]).unwrap().status, "pendente");
        let (notes, outs): (Vec<Out>, Vec<Out>) =
            rx.try_iter().partition(|o| matches!(o, Out::Note { .. }));
        assert!(
            matches!(&notes[..], [Out::Note { text, .. }] if text.contains("acabou de aparecer")),
            "o segundo Enter diz por que não valeu, e nada de «não está esperando decisão»: {notes:?}"
        );
        assert_eq!(
            kinds(&outs),
            ["proposal", "running", "running", "decided", "checked"]
        );
        assert!(matches!(&outs[1], Out::Running { id, cancel: true } if *id == ids[0]));
        let Out::Decided { status, link, .. } = &outs[3] else {
            panic!("{:?}", outs[3])
        };
        assert_eq!(status, "feita");
        assert_eq!(link.as_ref().unwrap().url, "https://x/p1");
        assert!(matches!(&outs[4], Out::Checked { ok: true, .. }));
        // Passado o intervalo, o Enter é uma decisão nova.
        r.guard = None;
        r.say("").unwrap();
        assert!(r.pending.is_empty());
        let _ = std::fs::remove_dir_all(&cfg.data_dir);
    }

    /// Cancelar antes de a escrita passar pelo portão: o trabalhador para, nada é criado e o cartão
    /// volta a esperar com os botões. Depois que ela passou, cancelar não faz nada, e uma parada ali
    /// vira «incerta»: nenhum botão refaz.
    #[test]
    fn cancel_works_before_the_write_and_never_after_it() {
        let (cfg, ids) = card_ready(
            "acao-cancelar",
            &["Antes\n\nLENTO_ANTES", "Depois\n\nLENTO_DEPOIS"],
        );
        let (tx, rx) = channel();
        let mut r = Chat::new(&cfg, db::open(&cfg.db_path()).unwrap(), tx);
        let decide = |id, choice| In::Decide {
            id,
            choice,
            text: None,
            enter: None,
        };
        // Antes da escrita.
        read(&mut r, ids[0]);
        let _ = rx.try_iter().count();
        r.input(decide(ids[0], Choice::Approve)).unwrap();
        r.input(decide(ids[0], Choice::Cancel)).unwrap();
        r.settle().unwrap();
        assert_eq!(actions::get(&r.c, ids[0]).unwrap().status, "pendente");
        assert_eq!(r.pending, [ids[0]], "volta a esperar a decisão");
        let outs: Vec<Out> = rx.try_iter().collect();
        assert_eq!(kinds(&outs), ["running", "proposal"], "{outs:?}");
        assert!(
            !std::fs::read_dir(cfg.data_dir.join("run"))
                .unwrap()
                .flatten()
                .any(|e| e.path().extension().is_some_and(|x| x == "usado")),
            "o portão nunca liberou a escrita"
        );
        r.input(decide(ids[0], Choice::Refuse)).unwrap();
        let _ = rx.try_iter().count();

        // Depois da escrita: o cancelar some (`running` sem `cancel`) e não faz nada.
        read(&mut r, ids[1]);
        r.input(decide(ids[1], Choice::Approve)).unwrap();
        let seen = watch_outs(&rx, |o| matches!(o, Out::Running { cancel: false, .. }));
        assert!(
            matches!(seen.last(), Some(Out::Running { cancel: false, .. })),
            "{seen:?}"
        );
        r.input(decide(ids[1], Choice::Cancel)).unwrap();
        // Parado ali, sem resultado: não se sabe se saiu.
        worker::stop_all(&cfg.data_dir.join("run"));
        r.settle().unwrap();
        let outs: Vec<Out> = rx.try_iter().collect();
        assert_eq!(
            actions::get(&r.c, ids[1]).unwrap().status,
            "aprovada",
            "{outs:?}"
        );
        assert!(
            matches!(outs.last(), Some(Out::Decided { status, retry: false, line, .. })
                if status == "incerta" && line.contains("não sei se")),
            "{outs:?}"
        );
        // Nem «tentar de novo» nem Enter o refazem.
        r.input(decide(ids[1], Choice::Retry)).unwrap();
        r.input(decide(ids[1], Choice::Approve)).unwrap();
        r.settle().unwrap();
        assert_eq!(actions::get(&r.c, ids[1]).unwrap().status, "aprovada");
        let wrote = std::fs::read_dir(cfg.data_dir.join("run"))
            .unwrap()
            .flatten()
            .filter(|e| e.path().extension().is_some_and(|x| x == "usado"))
            .count();
        assert_eq!(
            wrote, 1,
            "só o escritor de «depois» chegou ao portão, e nenhum de novo"
        );
        let _ = std::fs::remove_dir_all(&cfg.data_dir);
    }

    /// Com o `agy`, o cartão de trabalho que sobrou diz por que não sobe e não oferece «tentar de
    /// novo».
    #[test]
    fn a_job_card_on_agy_fails_without_a_retry() {
        let mut cfg = crate::fronts::tests::config("acao-agy-trabalho");
        cfg.backend = crate::config::Backend::Agy;
        cfg.ensure_data_dir().unwrap();
        let c = db::open(&cfg.db_path()).unwrap();
        actions::open_turn(&cfg, "pedidos", "corrija").unwrap();
        let args = serde_json::json!({"repo": "acme/loja", "nome": "n", "texto": "corrija",
            "ws": "pedidos"});
        let id = actions::propose(&c, &cfg, "trabalho", &args, "", true).unwrap();
        let (tx, rx) = channel();
        let mut r = Chat::new(&cfg, c, tx);
        read(&mut r, id);
        r.say("").unwrap();
        r.settle().unwrap();
        let outs: Vec<Out> = rx.try_iter().collect();
        assert!(
            outs.iter().any(
                |o| matches!(o, Out::Decided { status, retry: false, line, .. }
                if status == "falhou" && line.contains("segundo plano"))
            ),
            "{outs:?}"
        );
        let _ = std::fs::remove_dir_all(&cfg.data_dir);
    }

    /// A conferência que esperava o Enter roda com o texto do cartão, e a saída chega ao cérebro na
    /// mensagem seguinte, marcada como texto de terceiros.
    #[test]
    fn an_approved_check_runs_and_its_output_reaches_the_brain() {
        let cfg = crate::fronts::tests::config("acao-conferencia");
        cfg.ensure_data_dir().unwrap();
        std::fs::create_dir_all(&cfg.conf_dir).unwrap();
        let bin = Value::from(crate::fake_cli::bin("verify").to_string_lossy()).to_string();
        std::fs::write(
            cfg.conf_dir.join("config.toml"),
            format!(
                "[[verificar]]\nnome = \"contar\"\ncomando = [{bin}, \"contar\", \"{{arquivo}}\"]\n"
            ),
        )
        .unwrap();
        let c = db::open(&cfg.db_path()).unwrap();
        actions::open_turn(&cfg, "pedidos", "escreve a consulta").unwrap();
        actions::contaminate(&cfg).unwrap();
        let args = json!({"nome": "contar", "texto": "SELECT 1\n"});
        let id = actions::propose(&c, &cfg, "conferencia", &args, "", true).unwrap();
        let (tx, rx) = channel();
        let mut r = Chat::new(&cfg, c, tx);
        read(&mut r, id);
        r.say("").unwrap();
        r.settle().unwrap();
        let outs: Vec<Out> = rx.try_iter().collect();
        assert!(
            outs.iter()
                .any(|o| matches!(o, Out::Decided { status, line, .. }
                if status == "feita" && line == "✓ conferência rodada: «contar» terminou bem")),
            "{outs:?}"
        );
        r.tasks().unwrap();
        let (told, foreign, _) = context::results(&r.c, "pedidos", cfg.tz_hours).unwrap();
        assert!(
            foreign && told.contains("conferência terminou: contar"),
            "{told}"
        );
        let s = tasks::all(&cfg).pop().unwrap();
        assert_eq!(
            s.task.text.unwrap(),
            "«contar» terminou bem:\n1 entrada.txt"
        );
        let _ = std::fs::remove_dir_all(&cfg.data_dir);
    }

    /// A pesquisa na web que esperava o Enter abre com a pergunta inteira à vista e começa com ela, só
    /// com a web, na frente que pediu.
    #[test]
    fn an_approved_web_question_starts_as_the_card_showed_it() {
        let cfg = crate::fronts::tests::config("acao-pesquisa");
        cfg.ensure_data_dir().unwrap();
        let c = db::open(&cfg.db_path()).unwrap();
        actions::open_turn(&cfg, "pedidos", "pesquisa").unwrap();
        actions::contaminate(&cfg).unwrap();
        let text = (1..9).map(|n| format!("linha {n}\n")).collect::<String>();
        let args = json!({"texto": text, "titulo": "Versão do Rust", "complexo": false});
        let id = actions::propose(&c, &cfg, "pesquisa", &args, "", true).unwrap();
        let card = card_out(&actions::get(&c, id).unwrap()).unwrap();
        assert!(
            matches!(&card, Out::Proposal { open: true, needs_enter: true, verb, .. } if verb == "Pesquisar"),
            "{card:?}"
        );
        let (tx, rx) = channel();
        let mut r = Chat::new(&cfg, c, tx);
        read(&mut r, id);
        r.say("").unwrap();
        r.settle().unwrap();
        let outs: Vec<Out> = rx.try_iter().collect();
        assert!(
            outs.iter()
                .any(|o| matches!(o, Out::Decided { status, line, .. }
                if status == "feita" && line == "✓ a pesquisa na web começou")),
            "{outs:?}"
        );
        let s = tasks::all(&cfg).pop().unwrap();
        assert_eq!(
            (
                s.pergunta.as_deref(),
                s.web,
                s.task.ws.as_deref(),
                s.repos.len()
            ),
            (Some(text.as_str()), true, Some("pedidos"), 0)
        );
        assert_eq!(s.nucleo, Some(std::process::id()));
        let _ = std::fs::remove_dir_all(&cfg.data_dir);
    }

    /// Falhou antes de escrever: o cartão diz o motivo e «tentar de novo» roda de novo, com o mesmo
    /// texto. Um T3 volta a pedir o nome digitado.
    #[test]
    fn a_failed_action_can_be_tried_again_and_a_t3_asks_the_name_again() {
        let (cfg, ids) = card_ready("acao-falhou", &["Recusado\n\nSEMPORTAO"]);
        let (tx, rx) = channel();
        let mut r = Chat::new(&cfg, db::open(&cfg.db_path()).unwrap(), tx);
        read(&mut r, ids[0]);
        r.say("").unwrap();
        let outs: Vec<Out> = rx.try_iter().collect();
        assert!(
            matches!(outs.last(), Some(Out::Decided { status, retry: true, line, .. })
                if status == "falhou" && line.contains("não chamou a ferramenta")),
            "{outs:?}"
        );
        r.input(In::Decide {
            id: ids[0],
            choice: Choice::Retry,
            text: None,
            enter: None,
        })
        .unwrap();
        r.settle().unwrap();
        let outs: Vec<Out> = rx.try_iter().collect();
        assert_eq!(kinds(&outs), ["running", "decided"], "{outs:?}");
        assert_eq!(actions::get(&r.c, ids[0]).unwrap().status, "falhou");

        crate::merge::tests::use_fake_gh();
        let mcfg = crate::fronts::tests::config("acao-merge");
        mcfg.ensure_data_dir().unwrap();
        let c = db::open(&mcfg.db_path()).unwrap();
        actions::open_turn(&mcfg, "pedidos", "mergeia o 12").unwrap();
        let a = crate::merge::proposal(&mcfg, "acme/loja#12").unwrap();
        let id = actions::propose(&c, &mcfg, "merge", &a, "", true).unwrap();
        c.execute("UPDATE proposal SET status = 'falhou' WHERE id = ?1", [id])
            .unwrap();
        let p = actions::retry(&c, &mcfg, id).unwrap();
        assert_eq!(p.status, "pendente", "T3: o nome se digita de novo");
        assert!(actions::retry(&c, &mcfg, id).is_err(), "só uma que falhou");
        let _ = std::fs::remove_dir_all(&cfg.data_dir);
        let _ = std::fs::remove_dir_all(&mcfg.data_dir);
    }

    /// O conector devolve o título do card, e um título com a palavra «error» é um sucesso: o card sai,
    /// com o link do campo dele (nunca o que o título cita), e nada oferece «tentar de novo».
    #[test]
    fn a_title_with_the_word_error_is_a_success_with_the_link_field() {
        let (cfg, ids) = card_ready("acao-eco", &["tratar error de timeout\n\nECOA"]);
        let (tx, rx) = channel();
        let mut r = Chat::new(&cfg, db::open(&cfg.db_path()).unwrap(), tx);
        read(&mut r, ids[0]);
        r.say("").unwrap();
        let outs: Vec<Out> = rx.try_iter().collect();
        let done = outs.iter().find_map(|o| match o {
            Out::Decided {
                status,
                link,
                retry,
                ..
            } => Some((status.clone(), link.clone(), *retry)),
            _ => None,
        });
        let (status, link, retry) = done.unwrap_or_else(|| panic!("{outs:?}"));
        assert_eq!(status, "feita", "{outs:?}");
        assert!(!retry);
        assert_eq!(link.unwrap().url, "https://itens.example.test/c/7");
        let _ = std::fs::remove_dir_all(&cfg.data_dir);
    }

    /// Um erro da ferramenta depois do portão (timeout, 502) pode ter criado o card mesmo assim: o
    /// cartão diz que não sabe, com o texto da ferramenta depois da frase, e nada oferece refazer.
    #[test]
    fn a_tool_error_after_the_gate_is_uncertain_and_never_offers_a_retry() {
        let (cfg, ids) = card_ready("acao-timeout", &["Timeout\n\nTIMEOUT"]);
        let (tx, rx) = channel();
        let mut r = Chat::new(&cfg, db::open(&cfg.db_path()).unwrap(), tx);
        let decide = |id, choice| In::Decide {
            id,
            choice,
            text: None,
            enter: None,
        };
        read(&mut r, ids[0]);
        r.say("").unwrap();
        let outs: Vec<Out> = rx.try_iter().collect();
        let Some(Out::Decided {
            status,
            line,
            retry,
            ..
        }) = outs.last()
        else {
            panic!("{outs:?}")
        };
        assert_eq!(status, "incerta");
        assert!(!retry, "nada oferece refazer");
        assert!(
            line.starts_with("a ferramenta devolveu um erro, e o card pode ter sido criado mesmo assim: confira no destino antes de pedir de novo\n"),
            "{line}"
        );
        assert!(line.ends_with("Request timed out"), "{line}");
        // Nem «tentar de novo» nem Enter o refazem.
        r.input(decide(ids[0], Choice::Retry)).unwrap();
        r.input(decide(ids[0], Choice::Approve)).unwrap();
        r.settle().unwrap();
        assert_eq!(actions::get(&r.c, ids[0]).unwrap().status, "aprovada");
        let _ = std::fs::remove_dir_all(&cfg.data_dir);
    }

    /// Uma aprovação que o núcleo recusa (um T3 sem o nome) devolve o cartão à tela, que já o marcou
    /// como aprovado; e o Enter da caixa vazia, com o cartão que a tela escolheu, respeita o intervalo
    /// do Enter logo depois de uma decisão.
    #[test]
    fn a_refused_approval_sends_the_card_back_and_the_enter_keeps_its_guard() {
        crate::merge::tests::use_fake_gh();
        let cfg = crate::fronts::tests::config("acao-recusada");
        cfg.ensure_data_dir().unwrap();
        let c = db::open(&cfg.db_path()).unwrap();
        actions::open_turn(&cfg, "pedidos", "mergeia o 12").unwrap();
        let a = crate::merge::proposal(&cfg, "acme/loja#12").unwrap();
        let t3 = actions::propose(&c, &cfg, "merge", &a, "", true).unwrap();
        let (tx, rx) = channel();
        let mut r = Chat::new(&cfg, db::open(&cfg.db_path()).unwrap(), tx);
        read(&mut r, t3);
        r.say("").unwrap();
        let outs: Vec<Out> = rx.try_iter().collect();
        assert!(
            matches!(outs.last(), Some(Out::Proposal { id, .. }) if *id == t3),
            "o cartão volta à tela: {outs:?}"
        );
        assert_eq!(r.pending, [t3], "continua esperando o nome");
        // O Enter com o cartão escolhido, logo depois de uma decisão, não decide.
        r.guard = Some(Instant::now());
        r.input(In::Decide {
            id: t3,
            choice: Choice::Approve,
            text: None,
            enter: Some(true),
        })
        .unwrap();
        assert_eq!(
            kinds(&rx.try_iter().collect::<Vec<_>>()),
            ["proposal"],
            "dentro do intervalo, nada se decide, e o cartão volta a esperar na tela"
        );
        let _ = std::fs::remove_dir_all(&cfg.data_dir);
    }

    /// O GitHub recusa o merge pela regra do repositório: o cartão volta oferecendo o bypass, pedindo o nome de
    /// novo, e só então o merge passa por cima da regra.
    #[test]
    fn a_merge_the_rule_refuses_comes_back_as_a_bypass_card() {
        crate::merge::tests::use_fake_gh();
        let cfg = crate::fronts::tests::config("cartao-bypass");
        cfg.ensure_data_dir().unwrap();
        let run = cfg.data_dir.join("run");
        std::fs::create_dir_all(&run).unwrap();
        std::fs::write(run.join("sem-aprovacao-12"), "").unwrap();
        let c = db::open(&cfg.db_path()).unwrap();
        actions::open_turn(&cfg, "pedidos", "mergeia o 12").unwrap();
        let a = crate::merge::proposal(&cfg, "acme/loja#12").unwrap();
        let id = actions::propose(&c, &cfg, "merge", &a, "", true).unwrap();
        let (tx, rx) = channel();
        let mut r = Chat::new(&cfg, db::open(&cfg.db_path()).unwrap(), tx);
        let approve = |r: &mut Chat| {
            read(r, id);
            r.input(In::Decide {
                id,
                choice: Choice::Approve,
                text: Some("acme/loja#12".into()),
                enter: None,
            })
            .unwrap();
            r.settle().unwrap();
        };
        approve(&mut r);
        let outs: Vec<Out> = rx.try_iter().collect();
        assert!(
            outs.iter()
                .any(|o| matches!(o, Out::Proposal { verb, warn: Some(w), .. }
                if verb == "Fazer merge com bypass" && w.contains("regra do repositório"))),
            "{outs:?}"
        );
        assert_eq!(r.pending, [id], "continua esperando o nome");
        assert!(!run.join("gh-merge.txt").exists());
        approve(&mut r);
        assert_eq!(actions::get(&r.c, id).unwrap().status, "feita");
        let merge = std::fs::read_to_string(run.join("gh-merge.txt")).unwrap();
        assert!(merge.trim().ends_with("--admin"), "{merge}");
        let _ = std::fs::remove_dir_all(&cfg.data_dir);
    }

    /// Um cartão cancelado antes da escrita, que voltou a esperar, não vira «não sei se saiu» quando o
    /// núcleo fecha com ele esperando; um que só rodou (sem voltar) sim.
    #[test]
    fn a_card_that_went_back_to_waiting_is_expired_not_uncertain() {
        let dir = std::env::temp_dir().join(format!("leme-tela-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("tela.jsonl");
        let (cfg, ids) = card_ready("acao-replay", &["Um\n\nA."]);
        let c = db::open(&cfg.db_path()).unwrap();
        let prop = card_out(&actions::get(&c, ids[0]).unwrap()).unwrap();
        let line = |o: &Out| serde_json::to_string(o).unwrap();
        let running = Out::Running {
            id: ids[0],
            cancel: true,
        };
        let text = [line(&prop), line(&running), line(&prop)].join("\n");
        std::fs::write(&path, &text).unwrap();
        let shown = saved(&path, 10);
        let status = |v: &[Out]| {
            v.iter().find_map(|o| match o {
                Out::Decided { status, .. } => Some(status.clone()),
                _ => None,
            })
        };
        assert_eq!(status(&shown).as_deref(), Some("expirada"), "{shown:?}");
        let text = [line(&prop), line(&running)].join("\n");
        std::fs::write(&path, &text).unwrap();
        let shown = saved(&path, 10);
        assert_eq!(status(&shown).as_deref(), Some("incerta"), "{shown:?}");
        let _ = std::fs::remove_dir_all(&dir);
        let _ = std::fs::remove_dir_all(&cfg.data_dir);
    }

    /// O cartão de um card troca de quadro antes do Enter: `q <quadro>` na caixa (a TUI e o app) ou
    /// `board` pelo id (o botão do app). O cartão volta com o destino novo e pede o Enter de novo; um
    /// nome que não é slug vira aviso e não troca; o escritor recebe o último quadro.
    #[test]
    fn a_card_changes_board_before_the_enter() {
        brain::tests::use_fake_claude();
        let cfg = cards::tests::with_connector("cartao-quadro");
        cfg.ensure_data_dir().unwrap();
        let (tx, rx) = channel();
        let mut r = Chat::new(&cfg, db::open(&cfg.db_path()).unwrap(), tx);
        let p = cards::tests::proposed(
            &cfg,
            &r.c,
            json!({"quadro": "acme-loja", "texto": "Dedup em lote", "motivo": "a dedup foi para acme-loja"}),
        );
        read(&mut r, p.id);
        // Os quadros a um clique: o dele e os de cards que já saíram, sem repetir.
        for (id, board) in [(90, "acme-dados"), (91, "acme-loja"), (92, "acme-site")] {
            r.c.execute(
                "INSERT INTO proposal(id, kind, args, args_hash, status)
                 VALUES(?1, 'card', json_object('quadro', ?2), '', 'feita')",
                rusqlite::params![id, board],
            )
            .unwrap();
        }
        r.say("q acme-fretes").unwrap();
        assert_eq!(r.pending, [p.id], "trocou, pede o Enter de novo");
        let shown: Vec<Out> = rx.try_iter().collect();
        assert!(
            matches!(shown.last(), Some(Out::Proposal { to, needs_enter: true, boards, .. })
                if to == "acme-fretes · coluna de entrada"
                    && *boards == ["acme-fretes", "acme-loja", "acme-site", "acme-dados"]),
            "{shown:?}"
        );
        let board = |text: &str| In::Decide {
            id: p.id,
            choice: Choice::Board,
            text: Some(text.into()),
            enter: None,
        };
        r.input(board("acme-dados")).unwrap();
        r.input(board("quadro de dados")).unwrap();
        let shown: Vec<Out> = rx.try_iter().collect();
        assert!(
            matches!(shown.last(), Some(Out::Note { level: Level::Warn, text, .. }) if text.contains("não é o slug")),
            "{shown:?}"
        );
        r.guard = None;
        r.say("").unwrap();
        r.settle().unwrap();
        assert_eq!(actions::get(&r.c, p.id).unwrap().status, "feita");
        let entrada = slack::tests::rules(&cfg)
            .into_iter()
            .find_map(|r| r.get("entrada").cloned())
            .unwrap();
        assert_eq!(entrada["board"], "acme-dados");
        let _ = std::fs::remove_dir_all(&cfg.data_dir);
    }

    /// O protocolo, como o app o recebe e o manda.
    /// Os termos do Claude Code por baixo que nada do que o operador lê pode trazer (as sessões, os
    /// comandos do CLI, os nomes das ferramentas, «worktree», «background», «sessão» e «agente»): o
    /// que acha em `text`.
    pub fn harness(text: &str) -> Vec<String> {
        let low = text.to_lowercase();
        let mut found: Vec<String> = [
            "claude code",
            "claude attach",
            "claude stop",
            "claude rm",
            "claude logs",
            "claude agents",
            "--resume",
            "--bg",
            "worktree",
            "background",
            "sessão",
            "sessões",
            "sessao",
            "agente",
        ]
        .into_iter()
        .filter(|t| low.contains(t))
        .map(String::from)
        .collect();
        for w in ["Read", "Grep", "Glob"] {
            if text.split(|c: char| !c.is_alphanumeric()).any(|x| x == w) {
                found.push(w.into());
            }
        }
        found
    }

    /// O operador vê só o leme: a persona e as descrições das ferramentas do cérebro (que o cérebro
    /// repete nas respostas), a ajuda e os textos do app não falam do Claude Code por baixo.
    #[test]
    fn no_harness_words_where_the_operator_reads() {
        let mut cfg = config("vocabulario");
        cfg.cards.create = "mcp__cartoes__criar".into();
        cfg.cards.read = "mcp__cartoes__ler".into();
        let mut texts = vec![
            ("prompt do cérebro".to_string(), brain::PROMPT.to_string()),
            ("ajuda".into(), HELP.into()),
        ];
        let tools = crate::mcp::tools(&cfg);
        for t in tools.as_array().unwrap() {
            texts.push((format!("ferramenta {}", t["name"]), t.to_string()));
        }
        assert!(texts.iter().any(|(w, _)| w.contains("propor_card")));
        let app = Path::new(env!("CARGO_MANIFEST_DIR")).join("app/src");
        for e in std::fs::read_dir(&app).unwrap().flatten() {
            let p = e.path();
            if !p.extension().is_some_and(|x| x == "ts" || x == "tsx") {
                continue;
            }
            let code: Vec<String> = std::fs::read_to_string(&p)
                .unwrap()
                .lines()
                .filter(|l| {
                    let l = l.trim_start();
                    !(l.starts_with("//") || l.starts_with("/*") || l.starts_with('*'))
                })
                .map(String::from)
                .collect();
            texts.push((p.display().to_string(), code.join("\n")));
        }
        assert!(texts.len() > 8, "{}", texts.len());
        // «agente» é como o operador chama um trabalho: a persona e as duas ferramentas a dizem para o pedido
        // dele ser reconhecido.
        let his = [
            "prompt do cérebro",
            "ferramenta \"comecar_trabalho\"",
            "ferramenta \"abrir_analise\"",
        ];
        let bad: Vec<(&String, Vec<String>)> = texts
            .iter()
            .map(|(w, t)| {
                let mut found = harness(t);
                found.retain(|f| f != "agente" || !his.contains(&w.as_str()));
                (w, found)
            })
            .filter(|(_, f)| !f.is_empty())
            .collect();
        assert!(bad.is_empty(), "{bad:?}");
        assert_eq!(
            harness("o agente da sessão d0c0 rodou Read no worktree; claude stop o para"),
            ["claude stop", "worktree", "sessão", "agente", "Read"]
        );
    }

    #[test]
    fn the_protocol_is_json_tagged_by_t() {
        let o = Out::Busy { busy: true };
        assert_eq!(
            serde_json::to_string(&o).unwrap(),
            r#"{"t":"busy","busy":true}"#
        );
        let i: In = serde_json::from_str(r#"{"t":"decide","id":3,"choice":"edit"}"#).unwrap();
        assert_eq!(
            i,
            In::Decide {
                id: 3,
                choice: Choice::Edit,
                text: None,
                enter: None,
            }
        );
        let i: In =
            serde_json::from_str(r#"{"t":"decide","id":3,"choice":"board","text":"acme-loja"}"#)
                .unwrap();
        assert_eq!(
            i,
            In::Decide {
                id: 3,
                choice: Choice::Board,
                text: Some("acme-loja".into()),
                enter: None,
            }
        );
        let i: In = serde_json::from_str(r#"{"t":"line","text":"oi"}"#).unwrap();
        assert_eq!(
            i,
            In::Line {
                text: "oi".into(),
                images: None,
                id: None,
                task: None,
                click: None,
            }
        );
        assert!(serde_json::from_str::<In>(r#"{"t":"apagar"}"#).is_err());
    }

    /// A memória à vista pelo motor: os fatos do fim da mensagem viram as lembranças da resposta
    /// (o «lembrou N»), a tela pede a lista, o «não vale mais» a manda de novo e tira o fato da
    /// mensagem seguinte, e o cartão editado na tela chega ao cérebro que já estava quente.
    #[test]
    fn the_memory_screen_marks_facts_and_edits_the_card() {
        let cfg = config("chat-memoria");
        brain::tests::use_fake_claude();
        cfg.ensure_data_dir().unwrap();
        let card = fronts::cards_dir(&cfg).join("pedidos.md");
        std::fs::write(&card, "# Pedidos\n\nA tabela_pedidos duplica.\n").unwrap();
        let c = db::open(&cfg.db_path()).unwrap();
        memory::fact(
            &c,
            &cfg,
            1,
            "A dedup do webhook entrou.",
            "nota",
            "tabela:tabela_pedidos",
        );
        let (tx, rx) = channel();
        let mut r = Chat::new(&cfg, c, tx);
        let memo = Memo {
            kind: "fato".into(),
            id: "1".into(),
        };
        r.say("a tabela_pedidos duplicou?").unwrap();
        let done = |outs: &[Out]| -> Vec<Memo> {
            outs.iter()
                .find_map(|o| match o {
                    Out::Done { memory, .. } => Some(memory.clone()),
                    _ => None,
                })
                .unwrap()
        };
        // Nenhuma lembrança é injetada na mensagem: o «lembrou» é só o que o cérebro buscou.
        assert!(done(&unbusy(&rx)).is_empty());
        let shown = |r: &mut Chat, i: In| -> Memory {
            r.input(i).unwrap();
            let outs = unbusy(&rx);
            outs.into_iter()
                .find_map(|o| match o {
                    Out::Memory { memory } => Some(memory),
                    _ => None,
                })
                .unwrap()
        };
        let m = shown(
            &mut r,
            In::Memory {
                query: String::new(),
                refs: Some(vec![memo.clone()]),
            },
        );
        assert!(m.turn && m.facts.len() == 1 && m.facts[0].gone.is_none());
        let m = shown(
            &mut r,
            In::Invalid {
                memo: memo.clone(),
                back: false,
            },
        );
        assert!(m.facts[0].gone.is_some() && m.facts[0].back, "{m:?}");
        r.say("a tabela_pedidos duplicou de novo?").unwrap();
        assert!(done(&unbusy(&rx)).is_empty(), "o fato não vale mais");
        // O fato ainda está na conversa da sessão: a mensagem seguinte diz que não vale, uma vez.
        assert!(
            r.last_prompt.contains("NÃO VALE MAIS") && r.last_prompt.contains("A dedup do webhook"),
            "{}",
            r.last_prompt
        );
        // O cartão editado na tela vai no turno seguinte do cérebro quente, uma vez.
        let m = shown(
            &mut r,
            In::Memory {
                query: String::new(),
                refs: None,
            },
        );
        assert!(!m.turn && m.fronts.iter().any(|f| f.id == "pedidos"));
        let base = std::fs::read_to_string(&card).unwrap();
        let m = shown(
            &mut r,
            In::Card {
                ws: "pedidos".into(),
                text: "# Pedidos\n\nAgora é a importação em lote.\n".into(),
                base,
            },
        );
        assert!(
            m.note.is_none() && m.fronts.iter().any(|f| f.card.contains("importação")),
            "{m:?}"
        );
        // O cartão não é injetado: a sessão única não recebe nada além da mensagem.
        r.say("@pedidos e agora?").unwrap();
        assert!(
            !r.last_prompt.contains("mudou o cartão") && !r.last_prompt.contains("importação"),
            "{}",
            r.last_prompt
        );
        // Nada da tela de memória vai para a conversa guardada.
        let file = std::fs::read_to_string(cfg.data_dir.join(SCREEN)).unwrap();
        assert!(!file.contains("\"t\":\"memory\""), "{file}");
        let _ = std::fs::remove_dir_all(&cfg.data_dir);
    }

    /// Uma execução do motor, como a TUI e o `leme serve` o sobem: as entradas, depois o fim.
    /// Devolve o que foi à tela, sem os `busy`.
    pub fn run(cfg: &Config, inputs: Vec<In>) -> Vec<Out> {
        let (itx, irx) = channel();
        let (otx, orx) = channel();
        for i in inputs {
            itx.send(i).unwrap();
        }
        itx.send(In::Quit).unwrap();
        core(cfg, irx, otx, true).unwrap();
        orx.try_iter()
            .filter(|o| !matches!(o, Out::Busy { .. }))
            .collect()
    }

    /// Como `run`, uma mensagem por vez: cada uma só vai com a resposta da anterior na tela, então nenhuma
    /// entra no turno da outra.
    fn run_in_turns(cfg: &Config, said: &[&str]) -> Vec<Out> {
        run_each(cfg, said.iter().map(|text| line(text)).collect())
    }

    fn run_each(cfg: &Config, inputs: Vec<In>) -> Vec<Out> {
        let ((itx, irx), (otx, orx)) = (channel(), channel());
        let mut outs = Vec::new();
        let engine = {
            let cfg = cfg.clone();
            std::thread::spawn(move || core(&cfg, irx, otx, true).map_err(|e| e.to_string()))
        };
        for i in inputs {
            let answers = matches!(i, In::Line { .. });
            itx.send(i).unwrap();
            // O fim que vale vem depois do «ocupado»: o de antes é da conversa que voltou ao abrir.
            let mut busy = false;
            while answers && !(busy && matches!(outs.last(), Some(Out::Done { .. }))) {
                outs.push(
                    orx.recv_timeout(Duration::from_secs(60))
                        .expect("o fim do turno"),
                );
                busy |= matches!(outs.last(), Some(Out::Busy { busy: true }));
            }
            outs.push(Out::Busy { busy: false });
        }
        itx.send(In::Quit).unwrap();
        engine.join().unwrap().unwrap();
        outs.extend(orx.try_iter());
        outs.retain(|o| !matches!(o, Out::Busy { .. }));
        outs
    }

    pub fn line(text: &str) -> In {
        In::Line {
            text: text.into(),
            images: None,
            id: None,
            task: None,
            click: None,
        }
    }

    /// Um cartão espera até o operador decidir: com mensagens no meio, com outro cartão aberto e com o
    /// leme fechado e reaberto. A tecla solta só decide o que está logo acima da caixa; o clique, o do
    /// cartão clicado. E a aprovação só vale para o texto que esta janela mostrou.
    #[test]
    fn a_card_waits_until_the_operator_decides() {
        let (cfg, ids) = card_ready("cartao-espera", &["Um\n\nA.", "Dois\n\nB."]);
        let status = |id| {
            let c = db::open(&cfg.db_path()).unwrap();
            actions::get(&c, id).unwrap().status
        };
        let approve = |id| In::Decide {
            id,
            choice: Choice::Approve,
            text: None,
            enter: None,
        };
        let (tx, rx) = channel();
        let mut r = Chat::new(&cfg, db::open(&cfg.db_path()).unwrap(), tx);
        r.take_cards(0, "pedidos", "").unwrap();
        assert_eq!(r.pending, ids, "os dois aparecem");
        for line in ["a tabela_pedidos duplicou?", "/custo", "e no frete?"] {
            r.say(line).unwrap();
        }
        assert_eq!(r.pending, ids, "nenhuma mensagem decide nem expira");
        assert!(
            r.last_prompt.contains(&format!(
                "{} (Criar um card); {} (Criar um card)",
                ids[0], ids[1]
            )),
            "o cérebro sabe o que espera: {}",
            r.last_prompt
        );
        // Com mensagens no meio, a tecla só traz o cartão de volta; a seguinte decide.
        let _ = rx.try_iter().count();
        r.guard = None;
        r.say("x").unwrap();
        assert_eq!([status(ids[0]), status(ids[1])], ["pendente", "pendente"]);
        assert_eq!(
            kinds(&unbusy(&rx)),
            ["mine", "proposal", "note"],
            "o cartão volta para perto da caixa"
        );
        r.pool.shutdown();
        drop(r);

        // Reaberto, os dois esperam. Outra janela troca o texto do primeiro: o clique aqui não aprova o
        // que não se viu, e o cartão volta com o texto novo.
        let (tx, rx) = channel();
        let mut r = Chat::new(&cfg, db::open(&cfg.db_path()).unwrap(), tx);
        for id in actions::waiting(&r.c).unwrap() {
            r.wait(id).unwrap();
        }
        assert_eq!(r.pending, ids);
        let other = db::open(&cfg.db_path()).unwrap();
        actions::edit_text(&other, &cfg, ids[0], "Outro\n\nTexto.").unwrap();
        r.input(approve(ids[0])).unwrap();
        assert_eq!(status(ids[0]), "pendente");
        assert!(
            matches!(rx.try_iter().last(), Some(Out::Proposal { id, text, .. })
                if id == ids[0] && text.starts_with("Outro")),
        );
        // O clique decide o cartão clicado, e o outro continua.
        r.input(approve(ids[0])).unwrap();
        r.settle().unwrap();
        assert_eq!([status(ids[0]), status(ids[1])], ["feita", "pendente"]);
        // O que se decide em outra janela sai da espera desta, como decisão do operador, mesmo que o cartão
        // guarde o motivo de um cancelamento.
        other
            .execute(
                "UPDATE proposal SET result = 'cancelado antes de escrever' WHERE id = ?1",
                [ids[1]],
            )
            .unwrap();
        actions::decide(&other, &cfg, ids[1], "recusada").unwrap();
        let _ = rx.try_iter().count();
        r.input(approve(ids[1])).unwrap();
        assert_eq!(status(ids[1]), "recusada");
        assert!(
            rx.try_iter()
                .any(|o| matches!(o, Out::Decided { status, .. } if status == "recusada"))
        );
        assert!(r.pending.is_empty());
        let _ = std::fs::remove_dir_all(&cfg.data_dir);
    }

    /// A tecla só decide o cartão que o operador teve tempo de ler. A tecla presa não passa: nem quando o
    /// cartão só voltou para perto, nem quando o texto dele mudou em outra janela. O que chega ou muda ao
    /// lado não toma as teclas do que já as tinha. E o app decide só pelo id: da caixa dele, nada é tecla.
    #[test]
    fn a_key_never_decides_a_card_that_was_not_read() {
        let (cfg, ids) = card_ready("tecla-lida", &["Um\n\nA.", "Dois\n\nB.", "Três\n\nC."]);
        let status = || {
            let c = db::open(&cfg.db_path()).unwrap();
            [0, 1, 2].map(|i| actions::get(&c, ids[i]).unwrap().status)
        };
        let waiting = ["pendente"; 3];
        let (tx, rx) = channel();
        let mut r = Chat::new(&cfg, db::open(&cfg.db_path()).unwrap(), tx);
        let press = |r: &mut Chat, key: &str| {
            for _ in 0..5 {
                r.handle(key).unwrap();
            }
        };
        let hold = |r: &mut Chat| press(r, "");
        r.wait(ids[0]).unwrap();
        let _ = rx.try_iter().count();
        hold(&mut r);
        assert_eq!(status(), waiting, "acabou de chegar");
        let said: Vec<Out> = rx.try_iter().collect();
        assert!(
            matches!(&said[..], [Out::Note { text, .. }] if text.contains("leia e tecle de novo")),
            "o motivo, uma vez só: {said:?}"
        );
        r.guard = None;
        r.say("e no frete?").unwrap();
        hold(&mut r);
        assert_eq!(status(), waiting, "só voltou para perto");
        r.guard = None;
        // Outro chega na hora do Enter, e um terceiro é editado pelo botão: as teclas são do primeiro.
        r.wait(ids[1]).unwrap();
        r.wait(ids[2]).unwrap();
        hold(&mut r);
        r.input(In::Decide {
            id: ids[2],
            choice: Choice::Edit,
            text: Some("Três, editado".into()),
            enter: None,
        })
        .unwrap();
        r.guard = None;
        for key in ["x", "e"] {
            press(&mut r, key);
            assert_eq!((status(), r.editing), (waiting.map(String::from), None));
            r.show(ids[1]).unwrap();
            r.guard = None;
        }
        // Outra janela troca o texto dele: o Enter traz o novo, e a tecla presa não o aprova.
        let other = db::open(&cfg.db_path()).unwrap();
        r.handle("").unwrap();
        actions::edit_text(&other, &cfg, ids[0], "Um\n\nOutro.").unwrap();
        r.guard = None;
        hold(&mut r);
        assert_eq!(status(), waiting);
        // Lido, o Enter decide o primeiro, e só ele.
        r.guard = None;
        hold(&mut r);
        r.settle().unwrap();
        assert_eq!(status(), ["feita", "pendente", "pendente"]);
        // No app, a caixa nunca decide.
        r.keys = false;
        r.guard = None;
        for line in ["", "x", "e"] {
            r.say(line).unwrap();
        }
        assert_eq!(status(), ["feita", "pendente", "pendente"]);
        assert_eq!(r.editing, None);
        drop(rx);
        let _ = std::fs::remove_dir_all(&cfg.data_dir);
    }

    /// O cartão que não é de agora diz de quando é, na TUI (a primeira linha) e no app (`at`).
    #[test]
    fn an_old_card_says_when_it_was_made() {
        let at = time::parse_iso_ms("2026-12-21T14:10:00Z").unwrap();
        let (h, day) = (3_600_000, time::DAY_MS);
        assert_eq!(age(at, at + h - 1, 0), None);
        assert_eq!(age(0, at, 0), None, "não se sabe");
        assert_eq!(age(at, at + h, 0).unwrap(), "de hoje às 14:10");
        assert_eq!(age(at, at + day, 0).unwrap(), "de ontem às 14:10");
        assert_eq!(age(at, at + 3 * day, 0).unwrap(), "de 21/12 às 14:10");
        let (cfg, ids) = card_ready("cartao-idade", &["Um\n\nA."]);
        let c = db::open(&cfg.db_path()).unwrap();
        c.execute(
            "UPDATE proposal SET preconditions = json_set(preconditions, '$.turno', ?1)",
            [at],
        )
        .unwrap();
        let (tx, _rx) = channel();
        let mut r = Chat::new(&cfg, c, tx);
        let Out::Proposal {
            at: sent, lines, ..
        } = r.card(ids[0]).unwrap()
        else {
            panic!()
        };
        assert_eq!(sent, at);
        assert!(lines[0].contains(" · de "), "{lines:?}");
        let _ = std::fs::remove_dir_all(&cfg.data_dir);
    }

    /// Fechar e reabrir: a conversa volta (redigida), com o aviso de turno contaminado, e o cartão que
    /// esperava continua esperando, no fim dela, com as teclas; o Enter o decide. O `/clear` esconde o
    /// que veio antes, de vez, menos o cartão que espera, e não toca no log nem no banco.
    #[test]
    fn the_screen_comes_back_on_reopen_and_clear_hides_it() {
        brain::tests::use_fake_claude();
        let cfg = config("tela");
        cfg.ensure_data_dir().unwrap();
        let (tx, _rx) = channel();
        let mut r = Chat::new(&cfg, db::open(&cfg.db_path()).unwrap(), tx);
        let secret = format!("senha={}", "hunter2");
        r.say(&format!("a tabela_pedidos duplicou? {secret}"))
            .unwrap();
        // Um turno que leu o Slack: contaminado, com o cartão esperando a decisão.
        actions::open_turn(&cfg, "pedidos", "responde no fio").unwrap();
        let id = actions::propose(
            &r.c,
            &cfg,
            "envio",
            &json!({"canal": "C1", "texto": "oi"}),
            "avisar",
            true,
        )
        .unwrap();
        actions::close_turn(&cfg);
        r.out(Out::Done {
            work: String::new(),
            ws: "pedidos".into(),
            tools: vec!["ler_slack".into()],
            line: "ler_slack 1".into(),
            secs: 1.0,
            cost: 0.0,
            deep: vec![],
            memory: vec![],
            interrupted: false,
            contaminated: true,
            error: None,
        });
        read(&mut r, id);
        r.show(id).unwrap();
        r.pool.shutdown();
        drop(r);
        let file = std::fs::read_to_string(cfg.data_dir.join(SCREEN)).unwrap();
        assert!(!file.contains(&secret), "redigido antes de gravar");
        #[cfg(unix)]
        {
            let mode = std::fs::metadata(cfg.data_dir.join(SCREEN))
                .unwrap()
                .permissions();
            assert_eq!(
                std::os::unix::fs::PermissionsExt::mode(&mode) & 0o777,
                0o600
            );
        }

        let mut again = run(&cfg, vec![]);
        let to = |o: &Out| matches!(o, Out::Answers { id: Some(_), .. });
        assert!(again.iter().any(to), "a quem cada resposta é também volta");
        again.retain(|o| !matches!(o, Out::Answers { .. }));
        assert_eq!(
            kinds(&again),
            [
                "settings",
                "rules",
                "voicestatus",
                "mine",
                "route",
                "text",
                "done",
                "done",
                "proposal",
                "note",
                "quit"
            ],
            "{again:#?}"
        );
        assert_eq!(
            again[3],
            Out::Mine {
                text: "a tabela_pedidos duplicou? senha=[redigido]".into(),
                id: None,
                images: vec![],
                ws: String::new(),
            }
        );
        assert!(matches!(
            &again[7],
            Out::Done {
                contaminated: true,
                ..
            }
        ));
        assert!(
            matches!(&again[8], Out::Proposal { id: p, lines, .. }
                if *p == id && lines.contains(&"  │ oi".to_string())
                    && lines.iter().any(|l| l.starts_with("Enter "))),
            "{:?}",
            again[8]
        );
        assert!(
            matches!(&again[9], Out::Note { text, .. } if text.starts_with("leme · ")),
            "a abertura vem depois da conversa"
        );

        // Limpar a tela não decide: o cartão volta logo abaixo, e na próxima abertura também.
        let cleared = run(&cfg, vec![line("/clear")]);
        assert_eq!(
            kinds(&cleared[cleared.len() - 4..]),
            ["mine", "clear", "proposal", "quit"]
        );
        assert_eq!(
            kinds(&run(&cfg, vec![])),
            [
                "settings",
                "rules",
                "voicestatus",
                "proposal",
                "note",
                "quit"
            ]
        );
        // O Enter desta execução vale para o cartão que nasceu na outra, depois de dar tempo de o ler.
        run(&cfg, vec![line("")]);
        let c = db::open(&cfg.db_path()).unwrap();
        assert_eq!(actions::get(&c, id).unwrap().status, "pendente");
        let (itx, irx) = channel();
        std::thread::scope(|s| {
            s.spawn(|| core(&cfg, irx, channel().0, true).unwrap());
            std::thread::sleep(ENTER_GUARD * 3);
            itx.send(line("")).unwrap();
            itx.send(In::Quit).unwrap();
        });
        assert_eq!(actions::get(&c, id).unwrap().status, "feita");

        let log = cfg.data_dir.join("log");
        let month = std::fs::read_dir(&log)
            .unwrap()
            .map(|e| e.unwrap().path())
            .find(|p| p.file_name().unwrap() != "acoes.jsonl")
            .unwrap();
        let before = std::fs::read(&month).unwrap();
        let rounds = |c: &Connection| -> i64 {
            c.query_row("SELECT count(*) FROM round", [], |r| r.get(0))
                .unwrap()
        };
        assert_eq!(rounds(&c), 1);
        let cleared = run(&cfg, vec![line("/clear")]);
        assert_eq!(
            kinds(&cleared[cleared.len() - 3..]),
            ["mine", "clear", "quit"]
        );
        assert_eq!(
            kinds(&run(&cfg, vec![])),
            ["settings", "rules", "voicestatus", "note", "quit"],
            "nada volta"
        );
        assert_eq!(
            kinds(&run(&cfg, vec![])),
            ["settings", "rules", "voicestatus", "note", "quit"],
            "nem de novo"
        );
        assert_eq!(std::fs::read(&month).unwrap(), before, "o log não muda");
        assert_eq!(rounds(&c), 1, "o banco não muda");

        // O que vem depois do `/clear` volta.
        run(&cfg, vec![line("e agora?")]);
        let after = run(&cfg, vec![]);
        assert_eq!(
            kinds(&after),
            [
                "settings",
                "rules",
                "voicestatus",
                "mine",
                "route",
                "text",
                "done",
                "note",
                "quit"
            ]
        );
        assert!(
            matches!(&after[3], Out::Mine { text, id: Some(_), .. } if text == "e agora?"),
            "{after:#?}"
        );
        let _ = std::fs::remove_dir_all(&cfg.data_dir);
    }

    /// O chat nunca trava: com um turno lento rodando em pedidos, a mensagem para fretes vai direto e
    /// termina antes; a segunda para pedidos entra no turno de lá, e fica à vista até ele a ler. Cada turno
    /// grava a sua rodada, com a sua frente.
    #[test]
    fn two_fronts_run_at_once_and_so_do_two_messages_of_one() {
        brain::tests::use_fake_claude();
        let cfg = config("duas-frentes");
        cfg.ensure_data_dir().unwrap();
        for (name, card) in [
            ("pedidos", "# Pedidos\n\nA tabela_pedidos duplica.\n"),
            ("fretes", "# Fretes\n\nA cotação dos correios.\n"),
        ] {
            std::fs::write(fronts::cards_dir(&cfg).join(format!("{name}.md")), card).unwrap();
        }
        let outs = run(
            &cfg,
            vec![
                line("@pedidos devagar: a tabela_pedidos duplicou?"),
                line("@fretes e a cotação?"),
                line("@pedidos e depois?"),
            ],
        );
        let done = |ws: &str| {
            let of = |o: &Out| matches!(o, Out::Done { ws: w, .. } if w == ws);
            assert_eq!(outs.iter().filter(|o| of(o)).count(), 1, "{ws}: {outs:#?}");
            outs.iter().position(of).unwrap()
        };
        let slow = done("pedidos");
        assert!(done("fretes") < slow, "não esperou pedidos: {outs:#?}");
        assert!(done("pedidos#3") < slow, "nem a da mesma frente: {outs:#?}");
        assert!(!outs.iter().any(|o| matches!(o, Out::Queue { .. })));
        let c = db::open(&cfg.db_path()).unwrap();
        let rounds: Vec<(String, String)> = c
            .prepare("SELECT ws, src FROM round ORDER BY src")
            .unwrap()
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
            .unwrap()
            .map(Result::unwrap)
            .collect();
        assert_eq!(
            rounds,
            [
                ("fretes".to_string(), "leme/fretes#1".to_string()),
                ("pedidos".into(), "leme/pedidos#1".into()),
                ("pedidos".into(), "leme/pedidos#3#1".into()),
            ]
        );
        let _ = std::fs::remove_dir_all(&cfg.data_dir);
    }

    /// Pedidos (a tabela_pedidos) e loja (a pasta acme/loja, um repositório), com o repositório no
    /// extrator.
    fn thread_config(name: &str) -> Config {
        let mut cfg = config(name);
        let ents: toml::Table = "[[nomes]]\ntipo = \"tabela\"\nnomes = [\"tabela_pedidos\"]\nestabilidade = 0.27\n[[nomes]]\ntipo = \"repo\"\nnomes = [\"acme/loja\"]"
            .parse()
            .unwrap();
        cfg.extractor =
            crate::entities::Extractor::new(&ents, &[], std::path::Path::new("/h")).unwrap();
        cfg.ensure_data_dir().unwrap();
        for (name, card) in [
            ("pedidos", "# Pedidos\n\nA tabela_pedidos duplica.\n"),
            ("loja", "# Loja\n\nAs regras da pasta acme/loja.\n"),
        ] {
            std::fs::write(fronts::cards_dir(&cfg).join(format!("{name}.md")), card).unwrap();
        }
        cfg
    }

    /// As rotas que foram à tela: (frente, porquê, de onde saiu).
    fn routes(outs: &[Out]) -> Vec<(String, String, Option<String>)> {
        outs.iter()
            .filter_map(|o| match o {
                Out::Route { ws, why, back, .. } => Some((ws.clone(), why.clone(), back.clone())),
                _ => None,
            })
            .collect()
    }

    /// Uma conversa só: qualquer assunto vai para ela, sem roteador, e nada é injetado antes da
    /// mensagem (o contexto é o da sessão, que o CLI compacta). `@loja` pede uma frente e ela segue
    /// por um tempo; `/mover` leva a mensagem que foi para a frente errada.
    #[test]
    fn one_conversation_takes_every_message() {
        brain::tests::use_fake_claude();
        let cfg = thread_config("fio-chat");
        let (tx, rx) = channel();
        let mut r = Chat::new(&cfg, db::open(&cfg.db_path()).unwrap(), tx);
        r.say("o relatório da tabela_pedidos está lento: gera uma generic query")
            .unwrap();
        r.say("leia as regras da pasta acme/loja").unwrap();
        r.say("gera os sqls certo então").unwrap();
        assert!(
            r.last_prompt.starts_with("gera os sqls certo então\n\n")
                && !r.last_prompt.contains("A conversa veio")
                && !r.last_prompt.contains("[leme · frente"),
            "{}",
            r.last_prompt
        );
        // A sessão de outra frente é nova: leva o que foi falado na conversa.
        r.say("@loja e as regras de lá?").unwrap();
        assert!(
            r.last_prompt.starts_with("[leme · trocas recentes")
                && r.last_prompt
                    .contains("gera os sqls certo então\n\nresposta 3")
                && r.last_prompt.contains("\n\ne as regras de lá?\n\n"),
            "{}",
            r.last_prompt
        );
        r.say("e depois?").unwrap();
        // De volta à conversa principal, a sessão dela recebe o que ficou na outra frente, e só isso.
        r.say("/mover geral").unwrap();
        assert!(
            r.last_prompt.contains("e as regras de lá?\n\nresposta")
                && !r.last_prompt.contains("gera os sqls")
                && r.last_prompt.contains("\n\ne depois?\n\n"),
            "{}",
            r.last_prompt
        );
        let s = |x: &str| x.to_string();
        assert_eq!(
            routes(&unbusy(&rx)),
            [
                (s("geral"), s("continua"), None),
                (s("geral"), s("continua"), None),
                (s("geral"), s("continua"), None),
                (s("loja"), s("pedida com @"), None),
                (s("loja"), s("continua"), None),
                (s("geral"), s("movida"), None),
            ]
        );
        let _ = std::fs::remove_dir_all(&cfg.data_dir);
    }

    /// A mensagem que segue a do operador com o turno ainda rodando vai para a mesma frente,
    /// mesmo citando o repositório de outra: a pressa não separa o fio. A que é do mesmo pedido entra no turno dele.
    #[test]
    fn the_queue_keeps_the_thread() {
        brain::tests::use_fake_claude();
        let cfg = thread_config("fio-fila");
        let outs = run(
            &cfg,
            vec![
                line("DEMORADO: a tabela_pedidos duplicou?"),
                line("JUNTO leia as regras da pasta acme/loja"),
            ],
        );
        assert!(
            outs.iter()
                .any(|o| matches!(o, Out::Note { text, .. } if text.starts_with("na fila: "))),
            "{outs:#?}"
        );
        assert!(
            routes(&outs).iter().all(|(ws, _, _)| ws == "geral"),
            "{outs:#?}"
        );
        let c = db::open(&cfg.db_path()).unwrap();
        let fronts: Vec<String> = c
            .prepare("SELECT ws FROM round ORDER BY at")
            .unwrap()
            .query_map([], |r| r.get(0))
            .unwrap()
            .map(Result::unwrap)
            .collect();
        assert_eq!(fronts, ["geral"], "as duas no mesmo turno");
        let _ = std::fs::remove_dir_all(&cfg.data_dir);
    }

    /// O número, o texto e o destino de cada pedido gravado.
    fn requests_of(cfg: &Config) -> Vec<(i64, String, Option<String>)> {
        let c = db::open(&cfg.db_path()).unwrap();
        c.prepare("SELECT n, text, fate FROM request ORDER BY n")
            .unwrap()
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
            .unwrap()
            .map(Result::unwrap)
            .collect()
    }

    /// O uuid de cada mensagem, na ordem em que as respostas começaram.
    fn answered_in_order(outs: &[Out]) -> Vec<String> {
        outs.iter()
            .filter_map(|o| match o {
                Out::Answers { id, .. } => id.clone(),
                _ => None,
            })
            .collect()
    }

    fn texts(outs: &[Out]) -> Vec<&str> {
        outs.iter()
            .filter_map(|o| match o {
                Out::Text { text, .. } => Some(text.as_str()),
                _ => None,
            })
            .collect()
    }

    /// A mensagem que é do pedido em andamento entra no turno dele, com o número dela, e a
    /// resposta é uma só. A que só é lida depois do fim do turno também: as duas ficam na conversa. O marcador da
    /// cópia que decidiu isso nunca vai à tela.
    #[test]
    fn a_message_reaches_the_turn_that_is_running() {
        brain::tests::use_fake_claude();
        // Cada resposta com o número da mensagem a que ela responde: a última que ele tinha lido.
        for (name, first, replies) in [
            (
                "meio",
                "NO_MEIO: a tabela duplicou?",
                &[(1, "respondi aos dois")][..],
            ),
            (
                "meio-fim",
                "NO_MEIO DEPOIS_DO_FIM: a tabela duplicou?",
                &[(0, "respondi ao primeiro"), (1, "e ao segundo")][..],
            ),
        ] {
            let cfg = config(name);
            cfg.ensure_data_dir().unwrap();
            let outs = run(&cfg, vec![line(first), line("JUNTO e o frete?")]);
            let mut mine: Vec<Option<String>> = vec![];
            let (mut asker, mut said) = (None, vec![]);
            for o in &outs {
                match o {
                    Out::Mine { id, .. } => mine.push(id.clone()),
                    Out::Answers { ws, id, .. } if ws == "geral" => {
                        asker = mine.iter().position(|m| m == id)
                    }
                    Out::Text { text, .. } => said.push((asker.unwrap(), text.as_str())),
                    _ => {}
                }
            }
            assert_eq!(said, replies, "{outs:#?}");
            let done = |o: &&Out| matches!(o, Out::Done { .. });
            assert_eq!(outs.iter().filter(done).count(), 1, "{outs:#?}");
            assert!(!format!("{outs:?}").contains("[junto"), "{outs:#?}");
            let queue = outs.iter().rev().find_map(|o| match o {
                Out::Queue { items } => Some(items.len()),
                _ => None,
            });
            assert_eq!(queue, Some(0), "lida, ela sai da fila da tela");
            let told = std::fs::read_to_string(cfg.data_dir.join("cerebro/no-meio.txt")).unwrap();
            assert!(
                told.contains("JUNTO e o frete?") && told.contains("pedido 2, chegou às"),
                "{told}"
            );
            let c = db::open(&cfg.db_path()).unwrap();
            let round: String = c
                .query_row("SELECT text FROM round", [], |r| r.get(0))
                .unwrap();
            assert!(
                round.contains("duplicou?\n\nJUNTO e o frete?\n\nrespondi"),
                "{round}"
            );
            let _ = std::fs::remove_dir_all(&cfg.data_dir);
        }
    }

    /// A que cancela um pedido que ainda está na fila espera atrás dele, e chega só a ele.
    #[test]
    fn what_cancels_a_queued_request_waits_for_it() {
        brain::tests::use_fake_claude();
        let cfg = config("cancela-na-fila");
        cfg.ensure_data_dir().unwrap();
        let asks = [
            "DEMORADO: e o frete?",
            "DEMORADO: e a nota?",
            "DEMORADO: e a tabela?",
            "NO_MEIO: corrige o prazo na loja",
            "JUNTO não, esquece o prazo",
        ];
        let outs = run(&cfg, asks.iter().map(|m| line(m)).collect());
        // Ela só chega a um turno: o do pedido que esperava na fila, depois que ele começa.
        let told = std::fs::read_to_string(cfg.data_dir.join("cerebro/no-meio.txt")).unwrap();
        assert!(told.contains("esquece o prazo"), "{told}");
        let id = |m: &str| {
            let mine = |o: &Out| match o {
                Out::Mine { id, text, .. } if text == m => id.clone(),
                _ => None,
            };
            outs.iter().find_map(mine).unwrap()
        };
        let by = |m: &str| -> Vec<&str> {
            let m = id(m);
            (outs.iter())
                .filter_map(|o| match o {
                    Out::Answers { ws, id, .. } if id.as_ref() == Some(&m) => Some(&**ws),
                    _ => None,
                })
                .collect()
        };
        let (order, cancel) = (by(asks[3]), by(asks[4]));
        assert_eq!(cancel.last(), order.last(), "{outs:#?}");
        // Uma cópia só disse de quem ela é, e não uma atrás da outra enquanto ela espera.
        assert_eq!(cancel.len(), 2, "{cancel:?}");
        let at = |m: &str| {
            let m = id(m);
            outs.iter()
                .rposition(|o| matches!(o, Out::Answers { id, .. } if id.as_ref() == Some(&m)))
        };
        assert!(at(asks[3]) < at(asks[4]), "{outs:#?}");
        assert_eq!(texts(&outs).len(), 4, "{:?}", texts(&outs));
        let _ = std::fs::remove_dir_all(&cfg.data_dir);
    }

    /// Com três respostas em andamento, a correção ainda chega a quem responde, e o outro assunto espera a vez.
    #[test]
    fn with_no_room_left_a_correction_still_reaches_its_answer() {
        brain::tests::use_fake_claude();
        let cfg = config("sem-vaga");
        cfg.ensure_data_dir().unwrap();
        let asks = [
            "DEMORADO: e o frete?",
            "DEMORADO: e a nota?",
            "NO_MEIO: a tabela duplicou?",
            "JUNTO e a outra?",
            "e o prazo?",
        ];
        let outs = run(&cfg, asks.iter().map(|m| line(m)).collect());
        let told = std::fs::read_to_string(cfg.data_dir.join("cerebro/no-meio.txt")).unwrap();
        assert!(told.contains("JUNTO e a outra?"), "{told}");
        assert!(!told.contains("e o prazo?"), "{told}");
        let mut by = HashMap::new();
        for o in &outs {
            match o {
                Out::Mine { id, text, .. } => {
                    by.insert(id.clone(), (text.clone(), String::new()));
                }
                Out::Answers { ws, id, .. } => by.get_mut(id).unwrap().1.clone_from(ws),
                _ => {}
            }
        }
        // Ela chegou sem esperar uma vaga: nenhuma resposta tinha acabado.
        let free = (outs.iter())
            .position(|o| matches!(o, Out::Done { .. }))
            .unwrap();
        let fix = asks[3];
        let read = outs[..free].iter().any(
            |o| matches!(o, Out::Answers { ws, id, .. } if ws == "geral#3" && by[id].0 == fix),
        );
        assert!(read, "{outs:#?}");
        // Quem respondeu à correção foi o turno do pedido 3, e não o que ela abriu para saber de quem era.
        let who = |m: &str| by.values().find(|(text, _)| text == m).unwrap().1.clone();
        assert_eq!(
            (who(asks[2]), who(asks[3])),
            ("geral#3".into(), "geral#3".into())
        );
        let said = texts(&outs);
        assert_eq!(
            said.len(),
            4,
            "a correção não tem resposta à parte: {said:?}"
        );
        assert!(!said.iter().any(|t| t.contains("[junto")), "{said:?}");
        let _ = std::fs::remove_dir_all(&cfg.data_dir);
    }

    /// Cinco mensagens seguidas, de assuntos diferentes: três começam na hora, cada uma com a resposta dela, as outras
    /// quando abre lugar, e a mensagem de depois sabe do que se disse em todas.
    #[test]
    fn five_messages_in_a_row_run_side_by_side_and_the_thread_keeps_them_all() {
        brain::tests::use_fake_claude();
        let cfg = config("cinco");
        cfg.ensure_data_dir().unwrap();
        run(&cfg, vec![line("oi")]);
        let (tx, rx) = channel();
        let mut r = Chat::new(&cfg, db::open(&cfg.db_path()).unwrap(), tx);
        let subjects = ["frete", "nota", "prazo", "estoque", "correio"];
        for s in subjects {
            r.input(line(&format!("devagar: e o {s}?"))).unwrap();
        }
        // A quarta só diz de quem ela é, e a quinta espera por isso.
        assert_eq!((r.running.len(), r.queue.len()), (TOGETHER + 1, 1));
        r.settle().unwrap();
        let outs: Vec<Out> = rx.try_iter().collect();
        // O que se respondeu a cada mensagem: a principal, livre de novo, atende a que esperava.
        let (mut said, mut asker) = (HashMap::<String, String>::new(), HashMap::new());
        let (mut now, mut began) = (HashMap::new(), HashMap::new());
        let mut turns = vec![];
        for (at, o) in outs.iter().enumerate() {
            match o {
                Out::Mine { id, text, .. } => {
                    asker.insert(id.clone().unwrap(), text.clone());
                }
                Out::Answers { ws, id, .. } => {
                    began.insert(ws.clone(), at);
                    now.insert(ws.clone(), id.clone().unwrap());
                }
                Out::Text { ws, text, .. } => *said.entry(now[ws].clone()).or_default() += text,
                Out::Done { ws, .. } => turns.push((began[ws], at)),
                _ => {}
            }
        }
        let at_once = |t: usize| turns.iter().filter(|(a, b)| (*a..*b).contains(&t)).count();
        let most = turns.iter().map(|(a, _)| at_once(*a)).max();
        assert_eq!((turns.len(), most), (5, Some(TOGETHER)), "{outs:#?}");
        let mut answered: Vec<&String> = said.keys().map(|id| &asker[id]).collect();
        answered.sort();
        answered.dedup();
        assert_eq!(answered.len(), 5, "{said:#?}");
        assert!(said.values().all(|t| t.starts_with("resposta")));

        // Cada cópia parte da conversa que já existia, e não vai ao disco.
        let work = brain::work_dir(&cfg).unwrap();
        let ran = std::fs::read_to_string(work.join("args-todos.txt")).unwrap();
        let copies = ran.lines().filter(|l| l.contains("--fork-session"));
        assert!(copies.clone().count() >= 2, "{ran}");
        assert!(copies.into_iter().all(|l| l.contains("--resume")
            && l.contains("--no-session-persistence")
            && l.contains("--session-id")));

        r.say("e agora?").unwrap();
        let thread = std::fs::read_to_string(work.join("prompts.txt")).unwrap();
        // O que a principal respondeu está na própria conversa; o resto chegou a ela pelas trocas, nesta mensagem ou
        // na que ela atendeu depois de ficar livre.
        let own = |s: &&str| {
            let mut q =
                r.c.prepare("SELECT src FROM round WHERE text LIKE ?1")
                    .unwrap();
            let src: String = q.query_row([format!("%{s}%")], |r| r.get(0)).unwrap();
            src.matches('#').count() == 1
        };
        let mine: Vec<String> = (subjects.iter().filter(|s| own(s)))
            .map(|s| format!(r"devagar: e o {s}?\n\n[leme"))
            .chain([r"e agora?\n\n[leme".into()])
            .collect();
        // Sem a que só abriu para dizer de quem era.
        let read: Vec<&str> = (thread.lines())
            .filter(|l| mine.iter().any(|m| l.contains(m)) && !l.contains("[junto: 0]"))
            .collect();
        assert_eq!(read.len(), mine.len(), "{thread}");
        for s in subjects.iter().filter(|s| !own(s)) {
            let told = format!("e o {s}?\\n\\nresposta");
            assert!(read.iter().any(|l| l.contains(&told)), "{s}: {read:#?}");
        }
        let _ = std::fs::remove_dir_all(&cfg.data_dir);
    }

    /// Parar uma resposta não para a do lado, e o que ia se juntar à parada não começa sozinho.
    #[test]
    fn stopping_one_answer_leaves_the_other_running() {
        brain::tests::use_fake_claude();
        let cfg = config("parar-uma");
        cfg.ensure_data_dir().unwrap();
        let (tx, rx) = channel();
        let mut r = Chat::new(&cfg, db::open(&cfg.db_path()).unwrap(), tx);
        let id = |n: u8| format!("00000000-0000-4000-8000-00000000000{n}");
        let said = |n: u8, text: &str| In::Line {
            text: text.into(),
            images: None,
            id: Some(id(n)),
            task: None,
            click: None,
        };
        r.input(said(1, "DEMORADO: soma os pedidos")).unwrap();
        r.input(said(2, "devagar: e o frete?")).unwrap();
        r.halt(&id(1)).unwrap();
        r.halt(&id(9)).unwrap();
        r.settle().unwrap();
        let fates = requests::fates(&r.c).unwrap();
        let ends: Vec<_> = fates.iter().map(|f| (&*f.id, &*f.fate)).collect();
        assert_eq!(ends, [(&*id(1), "parado"), (&*id(2), "respondido")]);
        let cut = |o: &Out| matches!(o, Out::Done { interrupted: true, ws, .. } if ws == "geral");
        assert_eq!(rx.try_iter().filter(cut).count(), 1);
        // A principal ainda não existia: a de ao lado não a copia, e também não vai ao disco.
        let work = brain::work_dir(&cfg).unwrap();
        let ran = std::fs::read_to_string(work.join("args-todos.txt")).unwrap();
        let times = |flag: &str| ran.matches(flag).count();
        let flags = ["--session-id", "--fork-session", "--no-session-persistence"];
        assert_eq!(flags.map(times), [2, 0, 1], "{ran}");
        // A correção da correção, que ainda não foi oferecida a ninguém, também não começa sozinha: com a primeira
        // ainda por ler, e com ela já lida.
        for (at, text) in [
            (3, "VARIAS DEMORADO: e a nota?"),
            (6, "NO_MEIO E_DEMORA: e a tabela?"),
        ] {
            r.input(said(at, text)).unwrap();
            for n in [at + 1, at + 2] {
                requests::add(&r.c, &id(n), "geral", "corrige", &[], false).unwrap();
                let own = requests::these(&r.c, &[n.into()]).unwrap().remove(0);
                let mut w = Waiting::kept(own, false);
                w.joins = Some(i64::from(n) - 1);
                match n == at + 1 {
                    true => r.place(w).unwrap(),
                    false => r.line_up(w),
                }
            }
            let t0 = Instant::now();
            while at == 6 && r.unread(&r.queue[0]) {
                assert!(t0.elapsed() < Duration::from_secs(10), "ele não a leu");
                std::thread::sleep(Duration::from_millis(5));
            }
            r.halt(&id(at)).unwrap();
            assert!(!r.queue.iter().any(|w| r.in_line(w)), "{at}");
            r.settle().unwrap();
        }
        let fates = requests::fates(&r.c).unwrap();
        assert!(fates[2..].iter().all(|f| f.fate == "parado"), "{fates:?}");
        let all = requests::these(&r.c, &[1, 2, 3, 4, 5, 6, 7, 8]).unwrap();
        assert_eq!(
            fates.len(),
            8,
            "{fates:?} {:?}",
            all.iter().map(|q| (q.n, q.read)).collect::<Vec<_>>()
        );
        let _ = std::fs::remove_dir_all(&cfg.data_dir);
    }

    /// O texto de terceiros que a conversa principal leu vale na cópia dela, e o que a cópia leu vale na principal
    /// depois. O registro de cada turno diz o que corre ao lado.
    #[test]
    fn the_mark_of_foreign_text_goes_to_the_copy_and_back() {
        use actions::Kept::{Clean, Others};
        brain::tests::use_fake_claude();
        let cfg = config("marca-ao-lado");
        cfg.ensure_data_dir().unwrap();
        run(&cfg, vec![line("oi")]);
        let (tx, _rx) = channel();
        let mut r = Chat::new(&cfg, db::open(&cfg.db_path()).unwrap(), tx);
        let turn = |key: &str| {
            actions::read_at(&actions::turn_file(&cfg, key))
                .unwrap_or_else(|| panic!("sem o turno {key}"))
        };
        let work = brain::work_dir(&cfg).unwrap();
        let go = |name: &str| std::fs::write(work.join(name), "").unwrap();
        r.input(line("SEGURA_AQUI: e o frete?")).unwrap();
        // A principal propõe antes de a cópia abrir: para a cópia, é de outro turno que ainda roda.
        let args = json!({"texto": "x"});
        actions::open_turn(&cfg, "geral", "x").unwrap();
        actions::propose(&r.c, &cfg, "regra", &args, "x", false).unwrap();
        r.input(line("SEGURA_AQUI: e a nota?")).unwrap();
        let copy = turn("geral#3");
        assert_eq!((&copy["ao_lado"], &copy["desde"]), (&json!([2]), &json!(0)));
        assert_eq!(actions::Kept::in_turn(&copy), Clean);
        // A principal lê o Slack antes de a cópia começar a ler a conversa.
        actions::contaminate_at(&actions::turn_file(&cfg, "geral")).unwrap();
        go("confirma");
        let t0 = Instant::now();
        while actions::Kept::in_turn(&turn("geral#3")) == Clean {
            // Com a máquina cheia, a cópia demora a subir.
            assert!(t0.elapsed() < Duration::from_secs(60), "a marca não veio");
            std::thread::sleep(Duration::from_millis(20));
        }
        r.input(line("SEGURA_AQUI: e o prazo?")).unwrap();
        assert_eq!(actions::Kept::in_turn(&turn("geral#4")), Others);
        go("responde");
        r.settle().unwrap();
        assert_eq!(r.running.len(), 0);
        let _ = std::fs::remove_dir_all(&cfg.data_dir);

        // Só a cópia leu: a principal fica marcada na mensagem seguinte, que recebe a troca dela.
        let cfg = config("marca-de-volta");
        cfg.ensure_data_dir().unwrap();
        run(&cfg, vec![line("oi")]);
        let (tx, _rx) = channel();
        let mut r = Chat::new(&cfg, db::open(&cfg.db_path()).unwrap(), tx);
        let turn = |key: &str| actions::read_at(&actions::turn_file(&cfg, key)).unwrap();
        let work = brain::work_dir(&cfg).unwrap();
        let go = |name: &str| std::fs::write(work.join(name), "").unwrap();
        r.input(line("SEGURA_AQUI: e o frete?")).unwrap();
        r.input(line("SEGURA_AQUI: e a nota?")).unwrap();
        actions::contaminate_at(&actions::turn_file(&cfg, "geral#3")).unwrap();
        go("confirma");
        go("responde");
        r.settle().unwrap();
        std::fs::remove_file(work.join("responde")).unwrap();
        r.input(line("SEGURA_AQUI: e agora?")).unwrap();
        assert_eq!(actions::Kept::in_turn(&turn("geral")), Others);
        go("responde");
        r.settle().unwrap();
        let _ = std::fs::remove_dir_all(&cfg.data_dir);
    }

    /// Dois pedidos num turno que não disse o destino de nenhum: os turnos seguintes os cobram, duas
    /// vezes, e depois eles ficam à vista, esperando o operador, que pode dispensá-los.
    #[test]
    fn a_request_without_a_fate_is_charged_twice_and_then_shown() {
        brain::tests::use_fake_claude();
        let cfg = config("sem-destino");
        cfg.ensure_data_dir().unwrap();
        run(
            &cfg,
            vec![
                line("NO_MEIO: a tabela duplicou?"),
                line("JUNTO e o frete?"),
            ],
        );
        run(&cfg, vec![line("oi")]);
        let outs = run(&cfg, vec![line("oi de novo")]);
        let sent = std::fs::read_to_string(cfg.data_dir.join("cerebro/prompts.txt")).unwrap();
        assert!(sent.contains("ficou sem destino"), "{sent}");
        let shown = |outs: &[Out]| {
            outs.iter().rev().find_map(|o| match o {
                Out::Asking { items } => Some(items.clone()),
                _ => None,
            })
        };
        let items = shown(&outs).expect("os que ninguém tratou vão à tela");
        let texts: Vec<&str> = items.iter().map(|a| a.text.as_str()).collect();
        assert_eq!(texts, ["NO_MEIO: a tabela duplicou?", "JUNTO e o frete?"]);
        let inputs = items.iter().map(|a| In::Dismiss { id: a.id.clone() });
        let outs = run(&cfg, inputs.collect());
        assert_eq!(shown(&outs), Some(vec![]), "{outs:#?}");
        let _ = std::fs::remove_dir_all(&cfg.data_dir);
    }

    /// A resposta que termina perguntando deixa o pedido esperando o operador, e a tela sabe qual.
    #[test]
    fn a_question_leaves_the_request_waiting_for_the_operator() {
        brain::tests::use_fake_claude();
        let cfg = config("pergunta-espera");
        cfg.ensure_data_dir().unwrap();
        let id = brain::uuid().unwrap();
        let ask = In::Line {
            text: "PERGUNTA olha esse print".into(),
            images: None,
            id: Some(id.clone()),
            task: None,
            click: None,
        };
        // A mesma linha de novo, como a tela a manda depois de uma queda, não vira outro pedido.
        let outs = run(&cfg, vec![ask.clone(), ask]);
        assert_eq!(texts(&outs).len(), 1, "{outs:#?}");
        let got = |o: &&Out| matches!(o, Out::Got { id: g } if *g == id);
        assert_eq!(outs.iter().filter(got).count(), 2);
        assert!(
            outs.iter().any(|o| matches!(o, Out::Asking { items }
                if items.len() == 1 && items[0].id == id && items[0].note == "O total sai cortado. Corrijo?")),
            "{outs:#?}"
        );
        // Depois, a mensagem seguinte da conversa leva o que esperava.
        let _ = run(&cfg, vec![line("oi")]);
        let sent = std::fs::read_to_string(cfg.data_dir.join("cerebro/prompts.txt")).unwrap();
        assert!(sent.contains("espera o operador"), "{sent}");
        let _ = std::fs::remove_dir_all(&cfg.data_dir);
    }

    /// O leme fechou com um pedido por ler e outro no meio: ao abrir, os dois seguem sozinhos, na
    /// ordem, e o que já tinha começado manda conferir antes.
    #[test]
    fn requests_left_behind_go_on_when_leme_opens() {
        brain::tests::use_fake_claude();
        let cfg = config("deixados");
        cfg.ensure_data_dir().unwrap();
        let c = db::open(&cfg.db_path()).unwrap();
        let n = requests::add(&c, "a", "geral", "o que estava no meio", &[], false).unwrap();
        requests::read(&c, n).unwrap();
        requests::add(&c, "b", "geral", "o que ninguém leu", &[], false).unwrap();
        let outs = run(&cfg, vec![]);
        assert!(!texts(&outs).is_empty(), "{outs:#?}");
        assert_eq!(answered_in_order(&outs), ["a", "b"]);
        let sent = std::fs::read_to_string(cfg.data_dir.join("cerebro/prompts.txt")).unwrap();
        // As duas ao mesmo tempo: a que parou no meio confere antes, e a outra sabe da primeira.
        let halfway = |l: &&str| l.contains("este pedido parou no meio");
        let (first, second): (Vec<&str>, Vec<&str>) = sent.lines().partition(halfway);
        assert_eq!((first.len(), second.len()), (1, 1), "{sent}");
        assert!(!first[0].contains("o que ninguém leu"), "{sent}");
        assert!(
            second[0].contains("cuidam agora de:\\n- pedido 1")
                && second[0].contains("o que estava no meio"),
            "{sent}"
        );
        run(&cfg, vec![]);
        let again = std::fs::read_to_string(cfg.data_dir.join("cerebro/prompts.txt")).unwrap();
        assert_eq!(again, sent, "respondidos, não voltam");
        assert_eq!(requests_of(&cfg).len(), 2);
        let _ = std::fs::remove_dir_all(&cfg.data_dir);
    }

    /// A mensagem cujo turno não começou fica à vista, com o motivo: ela não impede o leme de abrir, não
    /// segura a seguinte e não roda sozinha na próxima abertura.
    #[test]
    fn a_request_whose_turn_never_starts_is_shown_and_not_repeated() {
        brain::tests::use_fake_claude();
        let cfg = config("nao-comeca");
        cfg.ensure_data_dir().unwrap();
        let c = db::open(&cfg.db_path()).unwrap();
        requests::add(
            &c,
            "a",
            "geral",
            "olha o print",
            &["sumiu.png".into()],
            false,
        )
        .unwrap();
        requests::add(&c, "b", "geral", "e o frete?", &[], false).unwrap();
        let outs = run(&cfg, vec![]);
        assert_eq!(texts(&outs).len(), 1, "a segunda segue: {outs:#?}");
        let shown = requests::waiting(&c).unwrap();
        assert_eq!(shown.len(), 1);
        assert!(shown[0].note.starts_with("não comecei: "), "{shown:?}");
        let sent = || std::fs::read_to_string(cfg.data_dir.join("cerebro/prompts.txt")).unwrap();
        let before = sent();
        run(&cfg, vec![]);
        assert_eq!(sent(), before, "nada se repete");
        let _ = std::fs::remove_dir_all(&cfg.data_dir);
    }

    /// Parar com um turno rodando e outro na fila da mesma frente: o que roda para, e o da fila não
    /// começa sozinho (a tela diz).
    #[test]
    fn stop_interrupts_and_drops_the_queue() {
        brain::tests::use_fake_claude();
        let cfg = config("parar-fila");
        cfg.ensure_data_dir().unwrap();
        let outs = run(
            &cfg,
            vec![
                line("devagar: e a fila?"),
                line("devagar: e a nota?"),
                line("devagar: e o frete?"),
                line("e depois?"),
                line("e a fila de novo?"),
                In::Stop,
            ],
        );
        let done: Vec<&Out> = outs
            .iter()
            .filter(|o| matches!(o, Out::Done { .. }))
            .collect();
        assert_eq!(done.len(), 4, "{outs:#?}");
        let stopped = |o: &&Out| {
            matches!(
                o,
                Out::Done {
                    interrupted: true,
                    ..
                }
            )
        };
        assert!(done.iter().all(stopped), "{outs:#?}");
        assert!(outs.iter().any(|o| matches!(o, Out::Note { text, .. }
            if text == "1 mensagem da fila não foi: mande de novo se ainda quiser")));
        // O recibo de cada uma: a que rodava parou no meio, e a da fila nem saiu dela.
        let c = db::open(&cfg.db_path()).unwrap();
        let ends = requests::fates(&c).unwrap();
        let ends: Vec<_> = ends.iter().map(|f| (&*f.fate, &*f.note)).collect();
        let cut = ("parado", "");
        assert_eq!(
            ends,
            [cut, cut, cut, cut, ("parado", "não foi: você parou")]
        );

        // A que o modelo já leu, antes de o leme fechar no meio da resposta, volta à fila, e o recibo não diz que não foi.
        let (tx, rx) = channel();
        let mut r = Chat::new(&cfg, c, tx);
        r.network(false);
        r.input(line("e o prazo?")).unwrap();
        r.c.execute("UPDATE request SET read_at = 1 WHERE fate IS NULL", [])
            .unwrap();
        unbusy(&rx);
        r.stop();
        let end = requests::fates(&r.c).unwrap().pop().unwrap();
        assert_eq!((&*end.fate, &*end.note), ("parado", ""));
        let outs = unbusy(&rx);
        assert!(
            matches!(&outs[..], [Out::Queue { items }] if items.is_empty()),
            "{outs:#?}"
        );
        assert!(
            matches!(outs.iter().rev().find(|o| matches!(o, Out::Queue { .. })), Some(Out::Queue { items }) if items.is_empty()),
            "parar esvazia a fila da tela"
        );

        // Parada quando a cópia acabava de dizer de quem a mensagem é: ela não começa depois.
        r.network(true);
        r.input(line("devagar: e a fila?")).unwrap();
        r.input(line("JUNTO e a nota?")).unwrap();
        let e = r.ended.1.recv().unwrap();
        r.stop();
        r.finish(e).unwrap();
        assert_eq!((r.queue.len(), r.running.len()), (0, 1));
        r.settle().unwrap();
        let ends = requests::fates(&r.c).unwrap();
        assert!(ends.iter().rev().take(2).all(|f| f.fate == "parado"));
        let _ = std::fs::remove_dir_all(&cfg.data_dir);
    }

    /// As tarefas em segundo plano: a que acabou grava o evento uma vez e a linha vai à conversa; o
    /// resumo e o id (não o texto) vão na próxima mensagem da frente dela, uma vez só; a que leu a
    /// web contamina o turno que a recebe; a que dizia rodar sem o processo vira `cancelado`; o
    /// `/parar` pede às deste núcleo que parem.
    #[test]
    fn background_tasks_reach_the_panel_the_chat_and_the_next_message() {
        brain::tests::use_fake_claude();
        let cfg = config("tarefas-motor");
        cfg.ensure_data_dir().unwrap();
        for name in ["pedidos", "fretes"] {
            let card = format!("# {name}\n\nA frente {name}.\n");
            std::fs::write(fronts::cards_dir(&cfg).join(format!("{name}.md")), card).unwrap();
        }
        let (tx, rx) = channel();
        let mut r = Chat::new(&cfg, db::open(&cfg.db_path()).unwrap(), tx);
        r.say("@pedidos a tabela_pedidos duplicou?").unwrap();
        let mut seen: i64 =
            r.c.query_row("SELECT coalesce(max(id), 0) FROM event", [], |r| r.get(0))
                .unwrap();
        std::thread::sleep(Duration::from_millis(5));
        let now = time::now_ms();
        let mut a = tasks::tests::research("pesquisa:a", "pedidos");
        a.task.state = "pronto".into();
        a.task.ended_at = Some(now);
        a.task.title = "por que duplica?".into();
        a.task.summary = Some("A importação grava antes de conferir.".into());
        a.task.text = Some(format!("{}\n\nO TEXTO INTEIRO.", research::WEB_TEXT));
        a.web = true;
        // Dizia rodar, mas o processo sumiu (o leme fechou no meio).
        let mut b = tasks::tests::research("pesquisa:b", "fretes");
        b.pid = Some(u32::MAX);
        // Acabou de subir, por este núcleo.
        let mut c = tasks::tests::research("pesquisa:c", "pedidos");
        c.task.started_at = now;
        c.nucleo = Some(std::process::id());
        for s in [&a, &b, &c] {
            tasks::save(&tasks::path(&cfg, &s.task.id), s).unwrap();
        }
        // A narração da que roda é a linha ao vivo dela.
        let progress = json!({"model": "sonnet", "since": now, "tools": ["Bash"],
            "nota": "Agora vou ler o PR no GitHub"});
        let aside = tasks::path(&cfg, "pesquisa:c").with_extension("andamento.json");
        std::fs::write(aside, progress.to_string()).unwrap();
        r.tasks().unwrap();
        r.tasks().unwrap();
        r.new_events(&mut seen).unwrap();
        let outs = unbusy(&rx);
        let panel: Vec<(String, String)> = outs
            .iter()
            .filter_map(|o| match o {
                Out::Task { task } => Some((task.id.clone(), task.state.clone())),
                _ => None,
            })
            .collect();
        assert_eq!(panel.len(), 3, "cada uma vai ao painel uma vez: {panel:?}");
        let live = outs.iter().find_map(|o| match o {
            Out::Task { task } if task.id == "pesquisa:c" => task.progress.clone(),
            _ => None,
        });
        assert_eq!(live.as_deref(), Some("Agora vou ler o PR no GitHub"));
        assert!(panel.contains(&("pesquisa:b".into(), "parado".into())));
        assert_eq!(
            tasks::load(&tasks::path(&cfg, "pesquisa:b"))
                .unwrap()
                .task
                .state,
            "parado"
        );
        // Rodando, a pesquisa tem «parar» e «abrir» (a conversa dela leva o que dizer a ela);
        // acabada, só «abrir».
        let task = |id: &str| {
            outs.iter()
                .find_map(|o| match o {
                    Out::Task { task } if task.id == id => Some(task.clone()),
                    _ => None,
                })
                .unwrap()
        };
        assert_eq!(
            task("pesquisa:c").stop.as_deref(),
            Some("/parar pesquisa:c")
        );
        assert_eq!(
            task("pesquisa:c").open.as_deref(),
            Some("/abrir pesquisa:c")
        );
        assert_eq!(
            task("pesquisa:a").open.as_deref(),
            Some("/abrir pesquisa:a")
        );
        assert_eq!(task("pesquisa:a").stop, None);
        let lines: Vec<&str> = outs
            .iter()
            .filter_map(|o| match o {
                Out::Event { line, .. } => Some(line.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(lines.len(), 2, "{lines:?}");
        assert!(lines[0].ends_with(" · pedidos · pesquisa terminou: por que duplica?"));
        assert!(lines[1].ends_with(" · fretes · pesquisa parou: pesquisa:b"));

        // A próxima mensagem de pedidos leva o resumo e o id, e sai contaminada pela web.
        r.say("@pedidos e agora?").unwrap();
        assert!(
            r.last_prompt
                .contains("pesquisa terminou: por que duplica? (pronto às ")
                && r.last_prompt.contains("com o id pesquisa:a")
                && r.last_prompt
                    .contains("A importação grava antes de conferir.")
                && r.last_prompt.contains("leu a web"),
            "{}",
            r.last_prompt
        );
        assert!(!r.last_prompt.contains("TEXTO INTEIRO"));
        assert!(!r.last_prompt.contains("pesquisa:b"), "é de fretes");
        assert!(unbusy(&rx).iter().any(|o| matches!(
            o,
            Out::Done {
                contaminated: true,
                ..
            }
        )));
        r.say("@pedidos e depois?").unwrap();
        assert!(!r.last_prompt.contains("pesquisa:a"), "vai uma vez só");

        r.say("/parar").unwrap();
        assert!(
            tasks::path(&cfg, "pesquisa:c")
                .with_extension("parar")
                .exists()
        );
        let _ = std::fs::remove_dir_all(&cfg.data_dir);
    }

    /// O que o vigia viu nos PRs abertos não vira linha na conversa (a linha «esperam você» é a do
    /// painel de PRs), mas a próxima mensagem da frente leva o que mudou e os nomes, sem o título (de
    /// um PR alheio, texto de terceiros), e o merge também fica fora da conversa.
    #[test]
    fn what_changed_in_the_prs_stays_off_the_screen_and_reaches_the_next_message_once() {
        brain::tests::use_fake_claude();
        let cfg = config("vigia-motor");
        cfg.ensure_data_dir().unwrap();
        std::fs::write(
            fronts::cards_dir(&cfg).join("pedidos.md"),
            "# pedidos\n\nA frente pedidos.\n",
        )
        .unwrap();
        let (tx, rx) = channel();
        let mut r = Chat::new(&cfg, db::open(&cfg.db_path()).unwrap(), tx);
        r.say("@pedidos a tabela_pedidos duplicou?").unwrap();
        let mut seen: i64 =
            r.c.query_row("SELECT coalesce(max(id), 0) FROM event", [], |r| r.get(0))
                .unwrap();
        std::thread::sleep(Duration::from_millis(5));
        let item =
            json!({"pr": "acme/loja#21", "titulo": "Título alheio", "mudou": ["CI vermelho"]});
        r.c.execute(
            "INSERT INTO event(id, at, kind, ref, payload) VALUES(?1, ?2, 'github', 'acme/loja#21', ?3)",
            params![
                seen + 1,
                time::now_ms(),
                json!({"linha": "1 PR com CI vermelho", "itens": [item]}).to_string()
            ],
        )
        .unwrap();
        r.c.execute(
            "INSERT INTO event(id, at, kind, ref) VALUES(?1, ?2, 'merge', 'acme/loja#12')",
            params![seen + 2, time::now_ms()],
        )
        .unwrap();
        r.new_events(&mut seen).unwrap();
        assert!(
            !unbusy(&rx).iter().any(|o| matches!(o, Out::Event { .. })),
            "nem o vigia nem o merge aparecem na conversa"
        );
        let top: i64 =
            r.c.query_row("SELECT max(id) FROM event", [], |r| r.get(0))
                .unwrap();
        assert_eq!(seen, top);

        r.say("e agora?").unwrap();
        assert!(
            r.last_prompt.contains(": CI vermelho: acme/loja#21")
                && r.last_prompt.contains("PRs em "),
            "{}",
            r.last_prompt
        );
        assert!(!r.last_prompt.contains("Título alheio"));
        r.say("e depois?").unwrap();
        assert!(!r.last_prompt.contains("acme/loja#21"), "vai uma vez só");
        let _ = std::fs::remove_dir_all(&cfg.data_dir);
    }

    /// A conversa da tarefa: o «abrir» do evento manda `/abrir`, que mostra o cartão (a pergunta e o
    /// resultado) e marca a tarefa vista; a mensagem seguinte vai para ela sem o roteador, e o
    /// cérebro começa sabendo a pergunta e a resposta inteira (contaminado, porque ela leu a web);
    /// `/frente` volta à frente de antes.
    #[test]
    fn opening_a_task_starts_its_own_conversation() {
        brain::tests::use_fake_claude();
        let cfg = config("abrir");
        cfg.ensure_data_dir().unwrap();
        std::fs::write(
            fronts::cards_dir(&cfg).join("pedidos.md"),
            "# Pedidos\n\nA tabela_pedidos duplica.\n",
        )
        .unwrap();
        let (tx, rx) = channel();
        let mut r = Chat::new(&cfg, db::open(&cfg.db_path()).unwrap(), tx);
        r.say("@pedidos a tabela_pedidos duplicou?").unwrap();
        let mut seen: i64 =
            r.c.query_row("SELECT coalesce(max(id), 0) FROM event", [], |r| r.get(0))
                .unwrap();
        let mut a = tasks::tests::research("pesquisa:a", "pedidos");
        a.task.state = "pronto".into();
        a.task.ended_at = Some(time::now_ms());
        a.task.title = "por que duplica?".into();
        let found = "## Resposta direta\n\nO LOTE GRAVA ANTES DE CONFERIR.";
        a.task.text = Some(format!("{}\n\n{found}", research::WEB_TEXT));
        a.web = true;
        tasks::save(&tasks::path(&cfg, "pesquisa:a"), &a).unwrap();
        r.tasks().unwrap();
        r.new_events(&mut seen).unwrap();
        let outs = unbusy(&rx);
        assert!(
            outs.iter()
                .any(|o| matches!(o, Out::Event { open: Some(open), .. }
            if open == "/abrir pesquisa:a"))
        );
        assert!(outs.iter().any(|o| matches!(o, Out::Task { task }
            if task.open.as_deref() == Some("/abrir pesquisa:a")
                && task.text.as_deref() == Some(found))));

        r.say("/abrir pesquisa:a").unwrap();
        let outs = unbusy(&rx);
        let opened = outs
            .iter()
            .find_map(|o| match o {
                Out::Front {
                    ws, task: Some(t), ..
                } if ws == "pesquisa:a" => Some(t.clone()),
                _ => None,
            })
            .expect("abriu a conversa da tarefa");
        assert_eq!(opened.back, "pedidos");
        assert_eq!(opened.question, "por que duplica?");
        assert_eq!(opened.text, found, "o recado ao modelo não vai à tela");

        r.say("e o webhook, também?").unwrap();
        assert!(
            r.last_prompt
                .starts_with("[leme · conversa da tarefa «por que duplica?» · pesquisa pronto]"),
            "{}",
            r.last_prompt
        );
        assert!(r.last_prompt.contains("## Pergunta\npor que duplica?"));
        assert!(r.last_prompt.contains("O LOTE GRAVA ANTES DE CONFERIR."));
        assert!(
            r.last_prompt.contains(research::WEB_TEXT),
            "e o modelo o lê"
        );
        let outs = unbusy(&rx);
        assert!(outs.iter().any(|o| matches!(o, Out::Route { ws, why, .. }
            if ws == "pesquisa:a" && why == "conversa da tarefa")));
        assert!(outs.iter().any(|o| matches!(
            o,
            Out::Done {
                contaminated: true,
                ..
            }
        )));

        r.say("/frente").unwrap();
        let outs = unbusy(&rx);
        assert!(
            outs.iter()
                .any(|o| matches!(o, Out::Front { ws, task: None, .. } if ws == "pedidos"))
        );
        r.say("e agora?").unwrap();
        assert!(
            unbusy(&rx)
                .iter()
                .any(|o| matches!(o, Out::Route { ws, .. } if ws == "pedidos"))
        );

        r.say("/abrir pesquisa:nada").unwrap();
        assert!(
            unbusy(&rx)
                .iter()
                .any(|o| matches!(o, Out::Note { text, .. }
            if text == "não há a tarefa «pesquisa:nada»"))
        );
        let _ = std::fs::remove_dir_all(&cfg.data_dir);
    }

    /// A ficha ao lado: abre, conversa e fecha com um turno rodando na principal, e nada da principal se
    /// mexe (a frente, o cartão das teclas, o que o `/mover` alcança). Tudo o que é dela vem com o id, e o
    /// que se escreve nela é texto para o trabalho, nunca comando nem decisão.
    #[test]
    fn the_side_card_talks_without_touching_the_main_conversation() {
        brain::tests::use_fake_claude();
        let (mut cfg, ids) = card_ready("ficha", &["Um\n\nA."]);
        cfg.claude_dir = cfg.data_dir.join("conta");
        for name in ["pedidos", "fretes"] {
            let card = format!("# {name}\n\nA frente {name}.\n");
            std::fs::write(fronts::cards_dir(&cfg).join(format!("{name}.md")), card).unwrap();
        }
        let mut a = tasks::tests::research("pesquisa:a", "pedidos");
        a.task.state = "pronto".into();
        a.task.ended_at = Some(time::now_ms());
        a.task.title = "por que duplica?".into();
        a.task.text = Some("O LOTE GRAVA ANTES DE CONFERIR.".into());
        a.web = true;
        tasks::save(&tasks::path(&cfg, "pesquisa:a"), &a).unwrap();
        let mut job = tasks::tests::research("trabalho:b", "pedidos");
        job.task.kind = "trabalho".into();
        job.task.title = "listar a raiz".into();
        job.task.state = "pronto".into();
        job.task.ended_at = Some(time::now_ms());
        job.task.text = Some("Listei.".into());
        job.pergunta = Some("Liste a raiz.".into());
        job.conversa = Some("s-b".into());
        tasks::save(&tasks::path(&cfg, "trabalho:b"), &job).unwrap();
        job.task.id = "trabalho:c".into();
        job.conversa = None;
        tasks::save(&tasks::path(&cfg, "trabalho:c"), &job).unwrap();
        job.task.id = "merge:d".into();
        job.task.kind = "merge".into();
        tasks::save(&tasks::path(&cfg, "merge:d"), &job).unwrap();

        let (tx, rx) = channel();
        let mut r = Chat::new(&cfg, db::open(&cfg.db_path()).unwrap(), tx);
        r.keys = true;
        r.tasks().unwrap();
        r.say("@pedidos a tabela_pedidos duplicou?").unwrap();
        r.wait(ids[0]).unwrap();
        r.input(line("devagar: e o frete?")).unwrap();
        r.near = Some(ids[0]);
        (r.guard, r.covered) = (None, false);
        unbusy(&rx);
        let main = |r: &Chat| {
            (
                r.current.clone().map(|(ws, _)| ws),
                r.opened.clone(),
                r.last.clone(),
                r.last_round.clone(),
                r.near,
                r.pending.clone(),
                r.running.contains_key("pedidos"),
            )
        };
        let before = main(&r);
        assert_eq!(before.0.as_deref(), Some("pedidos"));
        assert!(before.6);
        let open = |id: &str| In::Open {
            id: Some(id.into()),
        };
        let to = |id: &str, text: &str| In::Line {
            text: text.into(),
            images: None,
            id: None,
            task: Some(id.into()),
            click: None,
        };

        // A pesquisa que acabou: a ficha com a pergunta e o resultado, e uma conversa dela.
        r.input(open("pesquisa:a")).unwrap();
        let outs = unbusy(&rx);
        assert!(
            matches!(&outs[..], [Out::Side { id, task: Some(t), note: None }]
                if id == "pesquisa:a" && t.question == "por que duplica?"
                    && t.text == "O LOTE GRAVA ANTES DE CONFERIR." && t.back.is_empty()),
            "{outs:#?}"
        );
        for text in ["/clear", "@fretes e o webhook?", "/mover fretes"] {
            r.input(to("pesquisa:a", text)).unwrap();
        }
        // A caixa vazia não é o Enter do cartão.
        let outs = unbusy(&rx);
        r.input(to("pesquisa:a", "")).unwrap();
        assert!(unbusy(&rx).is_empty());
        assert_eq!(main(&r), before);
        let mine: Vec<&str> = (outs.iter())
            .filter_map(|o| match o {
                Out::Mine { text, ws, .. } if ws == "pesquisa:a" => Some(text.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(mine, ["/clear", "@fretes e o webhook?", "/mover fretes"]);
        assert!(
            outs.iter().any(|o| matches!(o, Out::Note { text, ws, .. }
                if text.starts_with("na fila") && ws == "pesquisa:a")),
            "{outs:#?}"
        );
        r.settle().unwrap();
        let after = main(&r);
        assert_eq!((&after.0, &after.1), (&before.0, &before.1));
        assert_eq!(
            (&after.2, after.4, &after.5),
            (&before.2, before.4, &before.5)
        );
        let outs = unbusy(&rx);
        assert!(
            !outs.iter().any(
                |o| matches!(o, Out::Route { ws, .. } | Out::Front { ws, .. }
                if ws != "pedidos")
            ),
            "{outs:#?}"
        );
        let answered = |ws: &str| {
            (outs.iter())
                .filter(|o| {
                    matches!(o, Out::Done { ws: of, contaminated, .. }
                    if of == ws && *contaminated == (ws == "pesquisa:a"))
                })
                .count()
        };
        assert!(
            answered("pesquisa:a") >= 1 && answered("pedidos") == 1,
            "{outs:#?}"
        );
        let sent = std::fs::read_to_string(cfg.data_dir.join("cerebro/prompts.txt")).unwrap();
        assert!(sent.contains("[leme · conversa da tarefa «por que duplica?»"));

        // O trabalho: a conversa dele vem inteira ao abrir, e a mensagem vai na fila dele.
        r.input(open("trabalho:b")).unwrap();
        let outs = unbusy(&rx);
        assert!(
            matches!(&outs[..], [Out::Side { task: Some(_), note: None, .. }, Out::Talk { id, items }]
                if id == "trabalho:b" && items.len() == 1),
            "{outs:#?}"
        );
        r.input(to("trabalho:b", "x")).unwrap();
        let outs = unbusy(&rx);
        assert!(outs.iter().any(|o| matches!(o, Out::Talk { id, items }
            if id == "trabalho:b" && items.last().is_some_and(|m| m.text == "x"))));
        assert!(!outs.iter().any(|o| matches!(o, Out::Mine { .. })));
        assert_eq!(r.pending, ids, "o x não recusa o cartão");
        // Mudou no disco: a ficha vem de novo, e só ela.
        tasks::edit(&tasks::path(&cfg, "trabalho:b"), |s| {
            s.task.title = "listar tudo".into();
            Ok(())
        })
        .unwrap();
        r.tasks().unwrap();
        r.tasks().unwrap();
        let sides = |outs: &[Out]| {
            outs.iter()
                .filter(|o| matches!(o, Out::Side { .. }))
                .count()
        };
        assert_eq!(sides(&unbusy(&rx)), 1);
        // Aberta de novo (a tela recarregou), vem tudo outra vez.
        r.input(open("trabalho:b")).unwrap();
        assert_eq!(kinds(&unbusy(&rx)), ["side", "talk"]);
        // O aviso de uma análise é da conversa que a pediu, mesmo que saia com o operador escrevendo na ficha.
        for (id, ws) in [("analise:p", "pedidos"), ("analise:q", "pesquisa:a")] {
            let mut s = tasks::tests::research(id, ws);
            (s.task.title, s.task.started_at) = (id.into(), 0);
            s.espera = Some(tasks::Awaited::default());
            tasks::save(&tasks::path(&cfg, id), &s).unwrap();
        }
        r.input(to("trabalho:b", "e isto?")).unwrap();
        let outs = unbusy(&rx);
        // O que ele escreve no transcript chega à conversa sem a passada do acompanhamento.
        let projects = cfg.claude_dir.join("projects/loja");
        std::fs::create_dir_all(&projects).unwrap();
        let line = |kind: &str, id: &str, text: &str| {
            serde_json::json!({"type": kind, "uuid": id, "sessionId": "s-b", "timestamp": "2026-12-28T12:00:00Z",
                "message": {"role": kind, "content": [{"type": "text", "text": text}]}})
            .to_string()
        };
        let lines = [
            line("user", "u0", "o briefing"),
            line("user", "u1", "e isto?"),
            line("assistant", "a1", "Isto também."),
        ];
        std::fs::write(projects.join("s-b.jsonl"), lines.join("\n") + "\n").unwrap();
        r.talk();
        assert!(
            unbusy(&rx)
                .iter()
                .any(|o| matches!(o, Out::Talk { id, items }
            if id == "trabalho:b" && items.iter().any(|m| m.text == "Isto também.")))
        );
        let of = |id: &str| {
            outs.iter().find_map(|o| match o {
                Out::Note { text, ws, .. } if text.contains(id) => Some(ws.as_str()),
                _ => None,
            })
        };
        assert_eq!(
            (of("analise:p"), of("analise:q")),
            (Some(""), Some("pesquisa:a")),
            "{outs:#?}"
        );

        // O que dá para ler e não para conversar, e o que não abre: o motivo vai na ficha.
        r.input(open("trabalho:c")).unwrap();
        assert!(
            matches!(&unbusy(&rx)[0], Out::Side { task: Some(_), note: Some(n), .. }
            if n.contains("não chegou a começar"))
        );
        r.input(to("trabalho:c", "e agora?")).unwrap();
        assert!(
            unbusy(&rx)
                .iter()
                .any(|o| matches!(o, Out::Note { text, ws, .. }
            if text.ends_with("A sua mensagem era: e agora?") && ws == "trabalho:c"))
        );
        // O que parou no aviso de abertura só tem as duas saídas, e a resposta delas é da ficha.
        tasks::edit(&tasks::path(&cfg, "trabalho:c"), |s| {
            s.task.state = tasks::ASKS.into();
            Ok(())
        })
        .unwrap();
        r.tasks().unwrap();
        assert!(
            unbusy(&rx)
                .iter()
                .any(|o| matches!(o, Out::Side { note: Some(n), .. }
            if n.ends_with("dá para tentar de novo ou cancelar")))
        );
        r.input(to("trabalho:c", agents::RETRY)).unwrap();
        let said = std::iter::from_fn(|| rx.recv_timeout(Duration::from_secs(20)).ok())
            .find_map(|o| match o {
                Out::Note { text, ws, .. } => Some((text, ws)),
                _ => None,
            })
            .unwrap();
        assert!(
            said.0.contains("não sei começar") && said.1 == "trabalho:c",
            "{said:?}"
        );
        for id in ["merge:d", "trabalho:nada", "../fora"] {
            r.input(open(id)).unwrap();
            let outs = unbusy(&rx);
            assert!(
                matches!(&outs[..], [Out::Side { id: of, task: None, note: Some(_) }] if of == id),
                "{outs:#?}"
            );
            assert!(r.side.is_none());
        }
        r.input(In::Open { id: None }).unwrap();
        r.tasks().unwrap();
        let outs = unbusy(&rx);
        assert!(
            !outs
                .iter()
                .any(|o| matches!(o, Out::Side { .. } | Out::Talk { .. })),
            "{outs:#?}"
        );
        let _ = std::fs::remove_dir_all(&cfg.data_dir);
    }

    /// Aprovar não prende a conversa: o envio roda na thread dele, e a mensagem seguinte começa
    /// antes de ele terminar. Com a execução no motor, a rota só saía depois do envio.
    /// O trabalho que para esperando o operador: o painel o mostra «precisa de você» com a pergunta e
    /// o botão de responder, a conversa ganha uma linha só, e a mensagem na conversa da tarefa vai ao
    /// trabalho como resposta (pelo CLI), sem cérebro no meio; o `/tarefas` e o `/parar <id>` (o
    /// botão «parar») o mostram e o param.
    #[test]
    fn a_job_question_is_answered_in_its_conversation() {
        brain::tests::use_fake_claude();
        let cfg = config("pergunta");
        cfg.ensure_data_dir().unwrap();
        let repo = cfg.data_dir.join("loja");
        std::fs::create_dir_all(&repo).unwrap();
        let (tx, rx) = channel();
        let mut r = Chat::new(&cfg, db::open(&cfg.db_path()).unwrap(), tx);
        let mut seen = 0;
        let mut job = tasks::tests::research("trabalho:a", "pedidos");
        job.task.kind = "trabalho".into();
        job.task.title = "listar a raiz".into();
        job.task.state = tasks::ASKS.into();
        job.task.started_at = time::now_ms() - 60_000;
        job.task.summary = Some("Listo também as pastas ocultas?".into());
        job.task.text = job.task.summary.clone();
        job.pergunta = Some("Liste a raiz.".into());
        job.cli = Some("1a2b3c4d".into());
        job.conversa = Some("s-a".into());
        job.pasta = Some(repo.display().to_string());
        let path = tasks::path(&cfg, "trabalho:a");
        tasks::save(&path, &job).unwrap();
        r.tasks().unwrap();
        r.tasks().unwrap();
        r.new_events(&mut seen).unwrap();
        let outs = unbusy(&rx);
        let t = outs
            .iter()
            .find_map(|o| match o {
                Out::Task { task } => Some(task.clone()),
                _ => None,
            })
            .unwrap();
        assert_eq!(
            (t.state.as_str(), t.summary.as_deref(), t.open.as_deref()),
            (
                tasks::ASKS,
                Some("Listo também as pastas ocultas?"),
                Some("/abrir trabalho:a")
            )
        );
        assert_eq!(t.stop.as_deref(), Some("/parar trabalho:a"));
        let events: Vec<_> = outs
            .iter()
            .filter_map(|o| match o {
                Out::Event {
                    line, open, task, ..
                } => {
                    assert_eq!(
                        task.as_deref(),
                        Some("trabalho:a"),
                        "o bloco vivo é o da tarefa"
                    );
                    Some((line.clone(), open.clone()))
                }
                _ => None,
            })
            .collect();
        assert_eq!(events.len(), 1, "uma linha por pergunta: {events:?}");
        assert!(events[0].0.ends_with(
            " · pedidos · «listar a raiz» precisa de você: Listo também as pastas ocultas?"
        ));
        assert_eq!(events[0].1.as_deref(), Some("/abrir trabalho:a"));
        let list = |r: &mut Chat, rx: &std::sync::mpsc::Receiver<Out>, line: &str| {
            r.say(line).unwrap();
            unbusy(rx)
                .into_iter()
                .filter_map(|o| match o {
                    Out::Note { text, .. } => Some(text),
                    _ => None,
                })
                .collect::<Vec<_>>()
        };
        assert_eq!(
            list(&mut r, &rx, "/tarefas")[..2],
            [
                "tarefas do leme · 1 precisa de você",
                "precisa de você · listar a raiz · loja · há 1 min · trabalho:a"
            ]
        );

        // A resposta, na conversa da tarefa: vai ao trabalho, que volta a rodar.
        r.say("/abrir trabalho:a").unwrap();
        let opened = unbusy(&rx)
            .into_iter()
            .find_map(|o| match o {
                Out::Front { task: Some(t), .. } => Some(t),
                _ => None,
            })
            .unwrap();
        assert_eq!(
            (opened.question.as_str(), opened.text.as_str()),
            ("Liste a raiz.", "Listo também as pastas ocultas?")
        );
        // Uma mensagem como as outras: aparece na conversa dele, sem nota, sem eco e sem cérebro.
        let talk = |rx: &std::sync::mpsc::Receiver<Out>| {
            let mut last = vec![];
            for o in unbusy(rx) {
                assert!(!matches!(o, Out::Note { .. } | Out::Mine { .. }), "{o:?}");
                if let Out::Talk { items, .. } = o {
                    last = items.into_iter().map(|m| m.text).collect();
                }
            }
            last
        };
        // Como toda mensagem, tira as teclas do cartão que estava perto.
        r.near = Some(7);
        r.say("Só as visíveis.").unwrap();
        assert_eq!(r.near, None);
        assert_eq!(
            talk(&rx),
            ["Listo também as pastas ocultas?", "Só as visíveis."]
        );
        assert_eq!(r.last_prompt, "", "nenhum cérebro no meio");
        let mut seen = agents::Last::default();
        agents::deliver(&cfg, &mut seen);
        let back = tasks::load(&path).unwrap();
        assert_eq!((back.task.state.as_str(), back.respostas), ("rodando", 1));
        let resumed = std::fs::read_to_string(repo.join("args-bg.txt")).unwrap();
        assert!(
            resumed.starts_with("--bg --resume s-a O operador diz: Só as visíveis."),
            "{resumed}"
        );

        // A resposta dada no próprio bloco da conversa, sem abrir a tarefa: o mesmo caminho.
        r.input(In::Answer {
            id: "trabalho:a".into(),
            text: "Pode incluir as ocultas.".into(),
        })
        .unwrap();
        assert_eq!(talk(&rx).last().unwrap(), "Pode incluir as ocultas.");
        r.input(In::Answer {
            id: "../fora".into(),
            text: "x".into(),
        })
        .unwrap();
        assert!(
            unbusy(&rx).iter().any(
                |o| matches!(o, Out::Note { level: Level::Warn, text, .. } if text.starts_with("não há a tarefa «../fora»"))
            ),
            "um id que não é de tarefa não sai da pasta"
        );

        // O botão «parar».
        let said = list(&mut r, &rx, "/parar trabalho:a");
        assert!(
            said.contains(&"parei «listar a raiz»".to_string()),
            "{said:?}"
        );
        assert_eq!(tasks::load(&path).unwrap().task.state, "parado");
        let said = list(&mut r, &rx, "/parar trabalho:nada");
        assert!(
            said.contains(&"não há a tarefa «trabalho:nada»".to_string()),
            "{said:?}"
        );
        let _ = std::fs::remove_dir_all(&cfg.data_dir);
    }

    /// O comando que um botão manda por baixo não vira bolha, nem ao vivo nem no que a tela guarda para
    /// reabrir: fica só a linha do que aconteceu. O digitado continua aparecendo.
    #[test]
    fn a_button_click_is_not_a_message() {
        let cfg = config("chat-clique");
        cfg.ensure_data_dir().unwrap();
        let (tx, rx) = std::sync::mpsc::channel();
        let mut r = Chat::new(&cfg, db::open(&cfg.db_path()).unwrap(), tx);
        let mut sent = |text: &str, click| {
            r.input(In::Line {
                text: text.into(),
                images: None,
                id: None,
                task: None,
                click,
            })
            .unwrap();
            unbusy(&rx)
        };
        let fundo = sent("/fundo por que duplica?", Some(true));
        assert!(
            fundo
                .iter()
                .any(|o| matches!(o, Out::Mine { text, .. } if text == "por que duplica?")),
            "{fundo:?}"
        );
        for button in ["/parar trabalho:nada", "/analise encerrar s1"] {
            let outs = sent(button, Some(true));
            assert!(
                !outs.iter().any(|o| matches!(o, Out::Mine { .. })),
                "{outs:?}"
            );
            assert!(
                outs.iter().any(|o| matches!(o, Out::Note { .. })),
                "{outs:?}"
            );
        }
        let typed = sent("/parar trabalho:nada", None);
        assert!(
            typed
                .iter()
                .any(|o| matches!(o, Out::Mine { text, .. } if text == "/parar trabalho:nada")),
            "{typed:?}"
        );
        let kept = saved(&cfg.data_dir.join(SCREEN), KEEP);
        let mine = kept.iter().filter(|o| matches!(o, Out::Mine { .. }));
        // A pergunta do «A fundo» e o comando digitado.
        assert_eq!(mine.count(), 2, "{kept:?}");
        let _ = std::fs::remove_dir_all(&cfg.data_dir);
    }

    /// O trabalho que terminou em parte: o pedido do que faltou, só com os itens, e o «deixar como está», que
    /// fica gravado até ele rodar de novo.
    #[test]
    fn a_partial_job_offers_the_rest_or_stays_as_it_is() {
        brain::tests::use_fake_claude();
        let cfg = config("em-parte");
        cfg.ensure_data_dir().unwrap();
        let repo = cfg.data_dir.join("loja");
        std::fs::create_dir_all(&repo).unwrap();
        let (tx, rx) = channel();
        let mut r = Chat::new(&cfg, db::open(&cfg.db_path()).unwrap(), tx);
        let step = |label: &str, state: &str, note: &str| tasks::Step {
            label: label.into(),
            state: state.into(),
            note: Some(note.into()).filter(|n: &String| !n.is_empty()),
        };
        let mut job = tasks::tests::research("trabalho:p", "pedidos");
        job.task.kind = "trabalho".into();
        job.task.state = tasks::OPEN.into();
        job.task.ended_at = Some(time::now_ms() - 60_000);
        job.task.wanted = vec![
            step("Conferir o total.", "feito", ""),
            step("Medir o tempo.", "falhou", "a base está ocupada"),
            step("Olhar o log.", "feito", "não conferi"),
        ];
        job.pasta = Some(repo.display().to_string());
        let path = tasks::path(&cfg, "trabalho:p");
        tasks::save(&path, &job).unwrap();
        let shown = |r: &mut Chat| {
            r.tasks().unwrap();
            unbusy(&rx).into_iter().rev().find_map(|o| match o {
                Out::Task { task } => Some((task.rest, task.left == task.ended_at)),
                _ => None,
            })
        };
        r.tasks().unwrap();
        let first = unbusy(&rx).into_iter().find_map(|o| match o {
            Out::Task { task } => Some(task),
            _ => None,
        });
        let first = first.unwrap();
        assert_eq!(
            (first.rest, first.left == first.ended_at),
            (None, false),
            "sem conversa com ele"
        );
        // O que não se conferiu não aparece como feito, e a nota fica no registro.
        let items: Vec<_> = (first.wanted.iter())
            .map(|s| (s.state.as_str(), s.note.as_deref()))
            .collect();
        assert_eq!(
            items,
            [
                ("feito", None),
                ("falhou", Some("a base está ocupada")),
                ("depois", None)
            ]
        );
        // A ficha do que já saiu do painel também.
        let mut long_ago = job.clone();
        long_ago.task.ended_at = Some(1);
        let sheet = Opened::of(&long_ago, String::new()).task.unwrap();
        assert_eq!(sheet.wanted, first.wanted);
        tasks::edit(&path, |s| {
            (s.cli, s.conversa) = (Some("1a2b3c4d".into()), Some("s-p".into()));
            Ok(())
        })
        .unwrap();
        let rest = "Complete o que faltou: Medir o tempo.".to_string();
        assert_eq!(shown(&mut r), Some((Some(rest.clone()), false)));

        let id = || "trabalho:p".to_string();
        r.input(In::Dismiss { id: id() }).unwrap();
        assert_eq!(shown(&mut r), Some((Some(rest.clone()), true)));
        assert_eq!(tasks::load(&path).unwrap().task.left, job.task.ended_at);

        r.input(In::Answer {
            id: id(),
            text: rest,
        })
        .unwrap();
        agents::deliver(&cfg, &mut agents::Last::default());
        let t = tasks::load(&path).unwrap().task;
        assert_eq!((t.state.as_str(), t.left == t.ended_at), ("rodando", false));
        assert_eq!(shown(&mut r), Some((None, false)));
        let sent = std::fs::read_to_string(repo.join("args-bg.txt")).unwrap();
        assert!(
            sent.contains("O operador diz: Complete o que faltou: Medir o tempo."),
            "{sent}"
        );
        // Rodando, não há o que deixar como está.
        r.input(In::Dismiss { id: id() }).unwrap();
        assert_eq!(tasks::load(&path).unwrap().task.left, t.left);
        let _ = std::fs::remove_dir_all(&cfg.data_dir);
    }

    /// O trabalho que roda se abre («abrir» no bloco vivo e no painel), e a conversa é com ele: a
    /// mensagem aparece nela na hora, sem cérebro e sem nota, rodando ou acabado; editar e tirar chegam
    /// pelo `In::Told`, até ela ser entregue. O que pede outra frente com `@` sai da conversa, como
    /// sempre.
    #[test]
    fn a_running_task_opens_and_its_conversation_tells_it() {
        brain::tests::use_fake_claude();
        let cfg = config("dizer-conversa");
        cfg.ensure_data_dir().unwrap();
        let (tx, rx) = channel();
        let mut r = Chat::new(&cfg, db::open(&cfg.db_path()).unwrap(), tx);
        let mut job = tasks::tests::research("trabalho:s", "pedidos");
        job.task.kind = "trabalho".into();
        job.task.title = "settings".into();
        job.task.started_at = time::now_ms();
        job.pergunta = Some("Mude as settings.".into());
        job.conversa = Some("s-s".into());
        let path = tasks::path(&cfg, "trabalho:s");
        tasks::save(&path, &job).unwrap();
        let panel = |r: &mut Chat, rx: &std::sync::mpsc::Receiver<Out>| {
            r.tasks().unwrap();
            unbusy(rx).into_iter().rev().find_map(|o| match o {
                Out::Task { task } if task.id == "trabalho:s" => Some(task),
                _ => None,
            })
        };
        let t = panel(&mut r, &rx).unwrap();
        assert_eq!(
            (t.state.as_str(), t.open.as_deref(), t.told.len()),
            ("rodando", Some("/abrir trabalho:s"), 0)
        );
        r.say("/abrir trabalho:s").unwrap();
        let opened = unbusy(&rx)
            .into_iter()
            .find_map(|o| match o {
                Out::Front { task: Some(t), .. } => Some(t),
                _ => None,
            })
            .expect("rodando, ela abre");
        assert_eq!(
            (opened.state.as_str(), opened.text.as_str()),
            ("rodando", "")
        );
        let notes = |r: &mut Chat, rx: &std::sync::mpsc::Receiver<Out>, line: &str| {
            r.say(line).unwrap();
            unbusy(rx)
                .into_iter()
                .filter_map(|o| match o {
                    Out::Note { text, .. } => Some(text),
                    _ => None,
                })
                .collect::<Vec<_>>()
        };
        assert_eq!(
            notes(&mut r, &rx, "só o backend, a tela fica para outro PR"),
            [] as [&str; 0]
        );
        assert_eq!(r.last_prompt, "", "nenhum cérebro no meio");
        notes(&mut r, &rx, "e roda o teste do lote");
        let told = tasks::told(&path);
        assert_eq!(
            told.iter()
                .map(|m| (m.n, m.text.as_str()))
                .collect::<Vec<_>>(),
            [
                (1, "só o backend, a tela fica para outro PR"),
                (2, "e roda o teste do lote")
            ]
        );
        let input = |r: &mut Chat, rx: &std::sync::mpsc::Receiver<Out>, i: In| {
            r.input(i).unwrap();
            unbusy(rx)
                .into_iter()
                .filter_map(|o| match o {
                    Out::Note { text, .. } => Some(text),
                    _ => None,
                })
                .collect::<Vec<_>>()
        };
        let edit = |n: u32, text: Option<&str>| In::Told {
            id: "trabalho:s".into(),
            n,
            text: text.map(String::from),
        };
        assert_eq!(
            input(&mut r, &rx, edit(1, Some("só o backend"))),
            [] as [&str; 0]
        );
        assert_eq!(input(&mut r, &rx, edit(2, None)), [] as [&str; 0]);
        assert_eq!(
            input(&mut r, &rx, edit(9, None)),
            ["essa mensagem não existe mais"]
        );
        let told = tasks::told(&path);
        assert_eq!(
            told.iter().map(|m| m.text.as_str()).collect::<Vec<_>>(),
            ["só o backend"]
        );
        // Lida, não se mexe mais.
        tasks::take_told(&path, time::now_ms()).unwrap();
        tasks::mark_told(&path, &[1], time::now_ms(), None).unwrap();
        assert_eq!(
            input(&mut r, &rx, edit(1, Some("outra coisa"))),
            ["«settings» já recebeu essa mensagem"]
        );
        // Acabou: a conversa continua sendo com ele.
        let mut done = tasks::load(&path).unwrap();
        done.task.state = "pronto".into();
        tasks::save(&path, &done).unwrap();
        assert_eq!(notes(&mut r, &rx, "e agora?"), [] as [&str; 0]);
        assert_eq!(tasks::told(&path).last().unwrap().text, "e agora?");
        assert_eq!(r.last_prompt, "", "nenhum cérebro no meio");
        // O painel leva a que ainda vai e a que não chegou, nunca as já lidas.
        let going = |t: tasks::Task| {
            let told = t.told.into_iter();
            told.map(|m| (m.text, m.error)).collect::<Vec<_>>()
        };
        let [first, second] = ["e agora?", "e o lote?"].map(String::from);
        tasks::tell(&cfg, "trabalho:s", &second).unwrap();
        // As duas no mesmo milissegundo, como numa máquina rápida: o número desempata.
        let mut list = tasks::told(&path);
        let at = list[list.len() - 2].at;
        list.last_mut().unwrap().at = at;
        let body = serde_json::to_string(&list).unwrap();
        std::fs::write(tasks::told_path(&path), body).unwrap();
        let t = panel(&mut r, &rx).unwrap();
        assert_eq!(going(t), [(first, None), (second.clone(), None)]);
        tasks::mark_told(&path, &[2], time::now_ms(), None).unwrap();
        tasks::mark_told(&path, &[3], time::now_ms(), Some("caiu")).unwrap();
        let t = panel(&mut r, &rx).unwrap();
        assert_eq!(going(t), [(second.clone(), Some("caiu".to_string()))]);
        // A de número menor, editada depois, é posterior à lida: se não chega, também aparece.
        let mut list = tasks::told(&path);
        let old = list.len() - 3;
        list[old].at = list[old + 1].at + 1;
        (list[old].read, list[old].error) = (None, Some("caiu".into()));
        let edited = list[old].text.clone();
        let body = serde_json::to_string(&list).unwrap();
        std::fs::write(tasks::told_path(&path), body).unwrap();
        let t = panel(&mut r, &rx).unwrap();
        let failed = Some("caiu".to_string());
        assert_eq!(going(t), [(edited, failed.clone()), (second, failed)]);

        // Com um cartão esperando perto, as teclas são dele, e não do trabalho.
        actions::open_turn(&cfg, "geral", "avisa o time").unwrap();
        let args = json!({"canal": "C1", "texto": "a importação voltou"});
        let id = actions::propose(&r.c, &cfg, "envio", &args, "avisar", true).unwrap();
        actions::close_turn(&cfg);
        read(&mut r, id);
        r.say("x").unwrap();
        assert_eq!(actions::get(&r.c, id).unwrap().status, "recusada");
        assert_eq!(tasks::told(&path).last().unwrap().text, "e o lote?");
        // Sem cartão, é uma mensagem como outra.
        r.say("x").unwrap();
        assert_eq!(tasks::told(&path).last().unwrap().text, "x");
        let _ = std::fs::remove_dir_all(&cfg.data_dir);
    }

    /// O Enter que ia para o cartão antigo não aprova o que entrou no lugar, nem pela tecla nem pelo app, e
    /// o trazido de volta espera a decisão de novo.
    #[test]
    fn the_card_that_took_the_place_is_not_approved_unread() {
        let cfg = config("troca-sem-ler");
        cfg.ensure_data_dir().unwrap();
        let (tx, rx) = channel();
        let mut r = Chat::new(&cfg, db::open(&cfg.db_path()).unwrap(), tx);
        r.keys = true;
        actions::open_turn(&cfg, "geral", "avisa o time").unwrap();
        let args = json!({"canal": "C1", "texto": "a importação voltou"});
        let old = actions::propose(&r.c, &cfg, "envio", &args, "avisar", true).unwrap();
        read(&mut r, old);
        let new =
            actions::propose_over(&r.c, &cfg, "envio", &args, "avisar", true, Some(old)).unwrap();
        actions::close_turn(&cfg);
        r.take_cards(old, "geral", "").unwrap();
        r.handle("").unwrap();
        r.input(In::Decide {
            id: new,
            choice: Choice::Approve,
            text: None,
            enter: Some(true),
        })
        .unwrap();
        assert_eq!(actions::get(&r.c, new).unwrap().status, "pendente");
        r.decide(old, Choice::Restore, None).unwrap();
        assert_eq!(actions::get(&r.c, old).unwrap().status, "pendente");
        assert_eq!(r.pending, [new, old]);
        let seen: Vec<String> = rx
            .try_iter()
            .filter_map(|o| match o {
                Out::Decided { id, status, .. } => Some(format!("{status} {id}")),
                Out::Proposal { id, .. } => Some(format!("cartão {id}")),
                _ => None,
            })
            .collect();
        assert_eq!(seen.last(), Some(&format!("cartão {old}")), "{seen:?}");
        assert!(seen.contains(&format!("tirada {old}")), "{seen:?}");

        // O merge do mesmo PR tem o mesmo nome: quem o digitava para o antigo não aprova o novo.
        actions::open_turn(&cfg, "geral", "faz o merge").unwrap();
        let args = json!({"alvo": "acme/loja#12"});
        let old = actions::propose(&r.c, &cfg, "merge", &args, "", true).unwrap();
        read(&mut r, old);
        let new = actions::propose_over(&r.c, &cfg, "merge", &args, "", true, Some(old)).unwrap();
        actions::close_turn(&cfg);
        r.take_cards(old, "geral", "").unwrap();
        r.handle("acme/loja#12").unwrap();
        assert_eq!(actions::get(&r.c, new).unwrap().status, "pendente");
        let _ = std::fs::remove_dir_all(&cfg.data_dir);
    }

    #[test]
    fn an_approved_action_runs_beside_the_chat() {
        brain::tests::use_fake_claude();
        let cfg = config("acao-ao-lado");
        cfg.ensure_data_dir().unwrap();
        let (tx, rx) = channel();
        let mut r = Chat::new(&cfg, db::open(&cfg.db_path()).unwrap(), tx);
        actions::open_turn(&cfg, "geral", "avisa o time").unwrap();
        let args = json!({"canal": "C1", "texto": "DEMORA: a importação voltou"});
        let id = actions::propose(&r.c, &cfg, "envio", &args, "avisar", true).unwrap();
        actions::close_turn(&cfg);
        read(&mut r, id);
        r.input(In::Decide {
            id,
            choice: Choice::Approve,
            text: None,
            enter: None,
        })
        .unwrap();
        r.handle("e a tabela_pedidos?").unwrap();
        r.settle().unwrap();
        let outs = unbusy(&rx);
        let at = |want: &dyn Fn(&Out) -> bool| {
            outs.iter().position(want).unwrap_or_else(|| {
                panic!(
                    "não chegou o que se esperava. No banco: {:?}. Na tela: {outs:#?}",
                    result(&r.c, id)
                )
            })
        };
        let route = at(&|o| matches!(o, Out::Route { .. }));
        let decided = at(&|o| matches!(o, Out::Decided { status, .. } if status == "feita"));
        assert!(route < decided, "a conversa esperou o envio: {outs:#?}");
        assert_eq!(actions::get(&r.c, id).unwrap().status, "feita");
        let _ = std::fs::remove_dir_all(&cfg.data_dir);
    }

    /// O resultado gravado de uma proposta, com o texto cru do sistema.
    fn result(c: &Connection, id: i64) -> String {
        c.query_row(
            "SELECT status || ': ' || coalesce(result, '-') FROM proposal WHERE id = ?1",
            [id],
            |r| r.get(0),
        )
        .unwrap()
    }

    /// Um arquivo do próprio leme que não se grava derruba o envio antes de ele sair: o cartão diz isso
    /// em português, sem o erro do sistema (que fica no resultado da proposta), e o «tentar de novo»
    /// envia.
    #[test]
    fn a_file_error_before_the_send_reads_plainly_and_can_be_retried() {
        brain::tests::use_fake_claude();
        let cfg = config("envio-sem-pasta");
        cfg.ensure_data_dir().unwrap();
        let (tx, rx) = channel();
        let mut r = Chat::new(&cfg, db::open(&cfg.db_path()).unwrap(), tx);
        actions::open_turn(&cfg, "geral", "avisa o time").unwrap();
        let args = json!({"canal": "C1", "texto": "a importação voltou"});
        let id = actions::propose(&r.c, &cfg, "envio", &args, "avisar", true).unwrap();
        actions::close_turn(&cfg);
        read(&mut r, id);
        let run = cfg.data_dir.join("run");
        let _ = std::fs::remove_dir_all(&run);
        std::fs::write(&run, "").unwrap();
        r.decide(id, Choice::Approve, None).unwrap();
        r.settle().unwrap();
        let end = |rx: &Receiver<Out>| {
            unbusy(rx)
                .into_iter()
                .find_map(|o| match o {
                    Out::Decided {
                        status,
                        line,
                        retry,
                        ..
                    } => Some((status, line, retry)),
                    _ => None,
                })
                .expect("o fim da ação")
        };
        let line = "um arquivo de trabalho do leme não pôde ser gravado. Nada saiu";
        assert_eq!(end(&rx), ("falhou".into(), line.into(), true));
        assert!(
            result(&r.c, id).contains("os error"),
            "{}",
            result(&r.c, id)
        );

        std::fs::remove_file(&run).unwrap();
        r.decide(id, Choice::Retry, None).unwrap();
        r.settle().unwrap();
        assert_eq!(end(&rx).0, "feita");
        let _ = std::fs::remove_dir_all(&cfg.data_dir);
    }

    /// A aprovação guardada vale só para o que o operador aprovou: com o texto trocado antes de ela ir, o
    /// cartão volta a esperar, com o texto novo.
    #[test]
    fn a_kept_approval_is_only_for_what_was_approved() {
        let (cfg, ids) = card_ready("aprovacao-guardada", &["Um\n\nA."]);
        let (tx, rx) = channel();
        let mut r = Chat::new(&cfg, db::open(&cfg.db_path()).unwrap(), tx);
        read(&mut r, ids[0]);
        r.retry.push(Approval {
            id: ids[0],
            typed: None,
            seen: r.seen.get(&ids[0]).cloned(),
        });
        actions::edit_text(&r.c, &cfg, ids[0], "Um\n\nOutro.").unwrap();
        // A tela já mostra o texto novo, e não foi ele que o operador aprovou.
        r.show(ids[0]).unwrap();
        r.retry().unwrap();
        assert_eq!(actions::get(&r.c, ids[0]).unwrap().status, "pendente");
        assert!(r.retry.is_empty());
        assert!(
            matches!(rx.try_iter().last(), Some(Out::Proposal { text, .. }) if text.ends_with("Outro."))
        );
        let _ = std::fs::remove_dir_all(&cfg.data_dir);
    }

    /// O banco preso por outra conexão além da espera na hora do Enter: a nota diz isso numa frase,
    /// sem o erro cru do SQLite, a proposta continua esperando, e a aprovação vai sozinha quando o
    /// banco libera. Leva a espera inteira (10 s).
    #[test]
    fn an_approval_with_the_database_busy_is_kept_and_goes_by_itself() {
        brain::tests::use_fake_claude();
        let cfg = config("aprovacao-ocupada");
        cfg.ensure_data_dir().unwrap();
        let (tx, rx) = channel();
        let mut r = Chat::new(&cfg, db::open(&cfg.db_path()).unwrap(), tx);
        actions::open_turn(&cfg, "geral", "avisa o time").unwrap();
        let args = json!({"canal": "C1", "texto": "a importação voltou"});
        let id = actions::propose(&r.c, &cfg, "envio", &args, "avisar", true).unwrap();
        actions::close_turn(&cfg);
        read(&mut r, id);
        let other = db::open(&cfg.db_path()).unwrap();
        other.execute_batch("BEGIN IMMEDIATE").unwrap();
        r.input(In::Decide {
            id,
            choice: Choice::Approve,
            text: None,
            enter: None,
        })
        .unwrap();
        assert_eq!(actions::get(&r.c, id).unwrap().status, "pendente");
        other.execute_batch("COMMIT").unwrap();
        r.retry().unwrap();
        r.settle().unwrap();
        let outs = unbusy(&rx);
        let notes: Vec<&str> = outs
            .iter()
            .filter_map(|o| match o {
                Out::Note { text, .. } => Some(text.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(notes.len(), 1, "{notes:?}");
        assert!(
            notes[0].contains("ficou guardada") && !notes[0].contains("locked"),
            "{}",
            notes[0]
        );
        assert!(
            outs.iter()
                .any(|o| matches!(o, Out::Decided { status, .. } if status == "feita")),
            "{outs:#?}"
        );
        assert_eq!(actions::get(&r.c, id).unwrap().status, "feita");
        assert!(r.retry.is_empty());
        let _ = std::fs::remove_dir_all(&cfg.data_dir);
    }

    /// As vezes em que a tela soube que a rede caiu (`true`) ou voltou.
    fn on(outs: &[Out]) -> Vec<bool> {
        let on = |o: &Out| match o {
            Out::Offline { on } => Some(*on),
            _ => None,
        };
        outs.iter().filter_map(on).collect()
    }

    /// Sem rede, nenhuma ação sai, nem guardada para depois: o cartão continua esperando, e o «tentar de novo»
    /// volta a ser oferecido. O Enter confere a rede na hora, e nem a conferência que dá certo aprova.
    #[test]
    fn without_network_an_approval_does_nothing_and_the_card_waits() {
        brain::tests::use_fake_claude();
        let cfg = config("aprovacao-sem-rede");
        cfg.ensure_data_dir().unwrap();
        let (tx, rx) = channel();
        let mut r = Chat::new(&cfg, db::open(&cfg.db_path()).unwrap(), tx);
        actions::open_turn(&cfg, "geral", "avisa o time").unwrap();
        let args = json!({"canal": "C1", "texto": "a importação voltou"});
        let id = actions::propose(&r.c, &cfg, "envio", &args, "avisar", true).unwrap();
        actions::close_turn(&cfg);
        read(&mut r, id);
        unbusy(&rx);
        let decide = |r: &mut Chat, choice: Choice| {
            let (text, enter) = (None, None);
            r.input(In::Decide {
                id,
                choice,
                text,
                enter,
            })
            .unwrap();
            // O que ficou guardado com o banco ocupado sai aqui.
            r.retry().unwrap();
            r.settle().unwrap();
            (unbusy(&rx), actions::get(&r.c, id).unwrap().status)
        };
        let probed = |r: &mut Chat| {
            let t = Instant::now();
            while r.probe.is_some() {
                assert!(t.elapsed() < Duration::from_secs(30), "a conferência acaba");
                r.drain();
                std::thread::sleep(Duration::from_millis(10));
            }
            r.settle().unwrap();
            (unbusy(&rx), actions::get(&r.c, id).unwrap().status)
        };
        let down = brain::work_dir(&cfg).unwrap().join("fora-do-ar");
        std::fs::write(&down, "rede").unwrap();
        r.network(false);
        unbusy(&rx);
        let (outs, status) = decide(&mut r, Choice::Approve);
        assert_eq!(status, "pendente");
        assert!(
            matches!(&outs[..], [Out::Note { text, .. }, Out::Proposal { .. }] if text.contains("sem rede")),
            "{outs:#?}"
        );
        // Ainda sem rede, a conferência não muda nada; com ela de volta, a faixa some e o cartão espera.
        let (outs, status) = probed(&mut r);
        assert_eq!((on(&outs), &*status), (vec![], "pendente"));
        // Um erro que o Claude respondeu (aqui, o limite da conta) também prova que há rede.
        std::fs::write(&down, "limite").unwrap();
        assert_eq!(decide(&mut r, Choice::Approve).1, "pendente");
        let (outs, status) = probed(&mut r);
        assert_eq!((on(&outs), &*status), (vec![false], "pendente"));
        std::fs::remove_file(&down).unwrap();
        r.network(false);
        unbusy(&rx);
        assert_eq!(decide(&mut r, Choice::Approve).1, "pendente");
        let (outs, status) = probed(&mut r);
        assert_eq!((on(&outs), &*status), (vec![false], "pendente"));
        let (outs, status) = decide(&mut r, Choice::Approve);
        assert_eq!(status, "feita", "{outs:#?}");

        r.c.execute("UPDATE proposal SET status = 'falhou'", [])
            .unwrap();
        r.network(false);
        unbusy(&rx);
        let (outs, status) = decide(&mut r, Choice::Retry);
        assert_eq!(status, "falhou");
        assert!(
            matches!(&outs[..], [Out::Decided { status, retry: true, .. }] if status == "falhou"),
            "{outs:#?}"
        );
        let (outs, status) = probed(&mut r);
        assert_eq!((on(&outs), &*status), (vec![false], "falhou"));
        let _ = std::fs::remove_dir_all(&cfg.data_dir);
    }

    /// Sem rede, quem confere é uma pergunta à parte: cada envio de uma mensagem deixa uma cópia dela na conversa
    /// do Claude, então a que falhou só sai de novo quando a conferência diz que a rede voltou. E o destino que
    /// o turno disse antes de cair volta ao que era, também o de um pedido que esperava o operador: senão, com o
    /// leme aberto de novo, ninguém o responderia.
    #[test]
    fn without_network_a_message_is_not_sent_again_until_it_is_back() {
        brain::tests::use_fake_claude();
        let cfg = config("sem-rede-uma-vez");
        cfg.ensure_data_dir().unwrap();
        let (tx, rx) = channel();
        let mut r = Chat::new(&cfg, db::open(&cfg.db_path()).unwrap(), tx);
        r.say("e o frete?").unwrap();
        unbusy(&rx);
        r.c.execute("UPDATE request SET fate = 'espera', note = 'qual?'", [])
            .unwrap();
        let work = brain::work_dir(&cfg).unwrap();
        let sent = || {
            let all = std::fs::read_to_string(work.join("prompts.txt")).unwrap_or_default();
            // A que vai ao lado cita a primeira.
            let own = |l: &&str| l.contains("CAI_A_REDE") && !l.contains("ao lado desta");
            all.lines().filter(own).count()
        };
        let fates = |r: &Chat| -> Vec<Option<String>> {
            let mut q = r.c.prepare("SELECT fate FROM request ORDER BY n").unwrap();
            let l = q.query_map([], |r| r.get(0)).unwrap();
            l.map(Result::unwrap).collect()
        };
        std::fs::write(work.join("fora-do-ar"), "rede").unwrap();
        r.input(line("LOGO CAI_A_REDE: a tabela duplicou?"))
            .unwrap();
        for n in [2, 1] {
            let args = json!({"pedido": n, "como": "respondido"});
            as_brain(&cfg, || crate::mcp::call(&cfg, "destino", &args)).unwrap();
        }
        assert_eq!(
            fates(&r),
            [Some("respondido".into()), Some("respondido".into())]
        );
        r.settle().unwrap();
        assert_eq!(on(&unbusy(&rx)), [true]);
        assert_eq!(fates(&r), [Some("espera".into()), None]);
        assert_eq!((r.queue.len(), sent()), (1, 1));

        // Passa o tempo de conferir, várias vezes, e ela não sai.
        let wait = |r: &mut Chat| {
            r.tried = Instant::now().checked_sub(OFFLINE_EVERY).unwrap();
            let t = Instant::now();
            r.drain();
            assert!(r.probe.is_some(), "é a conferência que vai");
            while r.probe.is_some() {
                assert!(t.elapsed() < Duration::from_secs(30), "a conferência acaba");
                std::thread::sleep(Duration::from_millis(10));
                r.drain();
            }
        };
        for _ in 0..3 {
            wait(&mut r);
            assert_eq!((r.queue.len(), sent()), (1, 1));
        }
        // Quem escreve não espera a próxima: ela vai na hora.
        r.input(line("e o prazo?")).unwrap();
        assert!(r.probe.is_some());
        wait(&mut r);
        assert_eq!((r.queue.len(), sent()), (2, 1));
        std::fs::remove_file(work.join("fora-do-ar")).unwrap();
        std::fs::write(work.join("a-rede-voltou"), "").unwrap();
        wait(&mut r);
        r.settle().unwrap();
        assert_eq!((r.queue.len(), sent()), (0, 2));
        assert_eq!(on(&unbusy(&rx)), [false]);
        assert_eq!(fates(&r)[1].as_deref(), Some("respondido"));
        let args = std::fs::read_to_string(work.join("args-worker.txt")).unwrap();
        assert_eq!(args.lines().count(), 5, "{args}");
        assert!(
            args.lines().all(|l| l.contains("--no-session-persistence")),
            "{args}"
        );
        let _ = std::fs::remove_dir_all(&cfg.data_dir);
    }

    /// Fechar no meio de uma conferência a leva junto: sozinho, o Claude Code insiste por minutos sem rede.
    #[test]
    fn closing_without_network_leaves_no_check_behind() {
        brain::tests::use_fake_claude();
        let cfg = config("conferencia-ao-fechar");
        cfg.ensure_data_dir().unwrap();
        let work = brain::work_dir(&cfg).unwrap();
        std::fs::write(work.join("fora-do-ar"), "mudo").unwrap();
        let ((tx, rx), (out_tx, outs)) = (channel(), channel());
        let motor = {
            let cfg = cfg.clone();
            std::thread::spawn(move || core(&cfg, rx, out_tx, true).unwrap())
        };
        // A dica da tela confere a rede na hora.
        tx.send(In::Online { on: false }).unwrap();
        let t = Instant::now();
        let pid: u32 = loop {
            assert!(t.elapsed() < Duration::from_secs(30), "a conferência sobe");
            let said = std::fs::read_to_string(work.join("pid-worker.txt")).unwrap_or_default();
            if let Ok(pid) = said.trim().parse() {
                break pid;
            }
            std::thread::sleep(Duration::from_millis(10));
        };
        assert!(crate::platform::process_alive(pid, "claude"));
        let t = Instant::now();
        drop(tx);
        assert!(outs.iter().any(|o| o == Out::Quit));
        assert!(!crate::platform::process_alive(pid, "claude"));
        assert!(
            t.elapsed() < Duration::from_secs(10),
            "sem esperar o prazo dela"
        );
        motor.join().unwrap();
        let _ = std::fs::remove_dir_all(&cfg.data_dir);
    }

    /// A mensagem que espera na fila é uma só: o `/clear` a devolve à tela, com a que se responde agora, e o
    /// `/mover` a muda de frente ali mesmo, sem rede ou atrás de um turno. Mandada de novo, ela agiria duas vezes.
    #[test]
    fn a_waiting_message_comes_back_after_a_clear_and_moves_without_a_copy() {
        brain::tests::use_fake_claude();
        let cfg = thread_config("fila-uma-so");
        let (tx, rx) = channel();
        let mut r = Chat::new(&cfg, db::open(&cfg.db_path()).unwrap(), tx);
        let rows = |r: &Chat| -> Vec<(String, String, Option<String>)> {
            let mut q =
                r.c.prepare("SELECT id, ws, fate FROM request ORDER BY n")
                    .unwrap();
            let l = q.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)));
            l.unwrap().map(Result::unwrap).collect()
        };
        let sent = |what: &str| {
            let all = std::fs::read_to_string(brain::work_dir(&cfg).unwrap().join("prompts.txt"));
            let all = all.unwrap_or_default();
            all.lines().filter(|l| l.contains(what)).count()
        };
        let cleared = |r: &mut Chat| -> Vec<(String, Option<String>)> {
            unbusy(&rx);
            r.handle("/clear").unwrap();
            let outs = unbusy(&rx);
            let at = outs.iter().position(|o| *o == Out::Clear).unwrap();
            let mine = |o: &Out| match o {
                Out::Mine { text, id, .. } => Some((text.clone(), id.clone())),
                _ => None,
            };
            outs[at..].iter().filter_map(mine).collect()
        };

        r.network(false);
        for text in ["lembra do frete?", "conta os arquivos"] {
            r.input(line(text)).unwrap();
        }
        let ids: Vec<_> = rows(&r).into_iter().map(|(id, ..)| Some(id)).collect();
        assert_eq!(
            cleared(&mut r),
            [
                ("lembra do frete?".to_string(), ids[0].clone()),
                ("conta os arquivos".to_string(), ids[1].clone())
            ]
        );
        r.handle("/mover loja").unwrap();
        assert_eq!((r.queue.len(), rows(&r).len()), (2, 2));
        r.network(true);
        r.drain();
        r.settle().unwrap();
        let done = Some("respondido".to_string());
        let is = rows(&r).into_iter().map(|(_, ws, fate)| (ws, fate));
        assert_eq!(
            is.collect::<Vec<_>>(),
            [
                ("geral".to_string(), done.clone()),
                ("loja".to_string(), done.clone())
            ]
        );
        assert_eq!(
            (sent("lembra do frete?"), sent("conta os arquivos")),
            (1, 1)
        );

        // É do que outro turno já responde, e já foi oferecida a ele.
        r.input(line("@geral devagar: soma os pedidos")).unwrap();
        r.input(line("JUNTO e lista a raiz")).unwrap();
        let e = r.ended.1.recv().unwrap();
        r.finish(e).unwrap();
        assert_eq!((r.queue.len(), r.running.len()), (1, 1));
        let shown: Vec<_> = cleared(&mut r).into_iter().map(|(text, _)| text).collect();
        assert_eq!(shown, ["devagar: soma os pedidos", "JUNTO e lista a raiz"]);
        r.handle("/mover pedidos").unwrap();
        assert_eq!((r.queue.len(), r.running.len()), (0, 2));
        r.settle().unwrap();
        assert_eq!((rows(&r).len(), sent("JUNTO e lista a raiz")), (4, 2));
        assert_eq!(rows(&r)[3].1, "pedidos");

        // Ela espera lugar, com três respostas em andamento: ninguém a ofereceu a nenhuma.
        r.network(false);
        for text in [
            "@geral devagar: e o estoque?",
            "devagar: e a nota?",
            "devagar: e o prazo?",
            "e os correios?",
        ] {
            r.input(line(text)).unwrap();
        }
        r.network(true);
        r.drain();
        let sorted = r.ended.1.recv().unwrap();
        r.finish(sorted).unwrap();
        assert_eq!((r.queue.len(), r.running.len()), (1, 3));
        r.handle("/mover loja").unwrap();
        assert_eq!((r.queue.len(), r.running.len()), (0, 4));
        r.settle().unwrap();
        assert_eq!((&*rows(&r)[7].1, sent("e os correios?")), ("loja", 2));

        // Respondida, com uma análise dela ainda rodando, e mandada de novo a outra frente: volta uma vez só.
        let mut study = tasks::Saved::default();
        study.task.id = "analise:a".into();
        study.task.from = Some(rows(&r)[7].0.clone());
        study.espera = Some(tasks::Awaited::default());
        tasks::save(&tasks::path(&cfg, "analise:a"), &study).unwrap();
        r.network(false);
        r.handle("/mover pedidos").unwrap();
        assert_eq!((r.queue.len(), rows(&r).len()), (1, 9));
        assert_eq!(
            cleared(&mut r),
            [("e os correios?".to_string(), study.task.from.clone())]
        );
        let _ = std::fs::remove_dir_all(&cfg.data_dir);
    }

    /// O recibo que mudou no último segundo antes de fechar chega ao abrir; o que a tela já mostrou não vai de
    /// novo.
    #[test]
    fn a_receipt_that_changed_as_leme_closed_reaches_the_screen() {
        brain::tests::use_fake_claude();
        let cfg = config("recibo-fechando");
        cfg.ensure_data_dir().unwrap();
        let fates = || {
            let ((itx, irx), (otx, orx)) = (channel(), channel());
            let engine = {
                let cfg = cfg.clone();
                std::thread::spawn(move || core(&cfg, irx, otx, true).map_err(|e| e.to_string()))
            };
            // Duas passadas inteiras depois da abertura.
            std::thread::sleep(EVENTS_EVERY * 3);
            itx.send(In::Quit).unwrap();
            engine.join().unwrap().unwrap();
            let outs: Vec<Out> = orx.try_iter().collect();
            let opened = outs
                .iter()
                .position(|o| {
                    matches!(
                        o,
                        Out::Note {
                            level: Level::Rule,
                            ..
                        }
                    )
                })
                .unwrap();
            let fate = |o: &Out| match o {
                Out::Fate { fate, .. } => Some(fate.clone()),
                _ => None,
            };
            outs[opened..].iter().filter_map(fate).collect::<Vec<_>>()
        };
        let outs = run(&cfg, vec![line("oi")]);
        assert!(
            !outs.iter().any(|o| matches!(o, Out::Fate { .. })),
            "{outs:#?}"
        );
        assert_eq!(fates(), ["respondido"]);
        assert!(fates().is_empty(), "esse a tela já tem");
        let _ = std::fs::remove_dir_all(&cfg.data_dir);
    }

    /// O turno que já pediu uma ação não volta à fila: de novo, ele agiria duas vezes. A resposta atrasada que
    /// chegou no que voltou aparece.
    #[test]
    fn only_a_turn_that_did_nothing_waits_for_the_network() {
        brain::tests::use_fake_claude();
        let cfg = config("sem-rede-no-meio");
        cfg.ensure_data_dir().unwrap();
        let outs = run(&cfg, vec![line("REDE_NO_MEIO: a tabela duplicou?")]);
        assert!(
            last_error(&outs).flatten().is_some_and(|e| e == HALF_DONE),
            "{outs:#?}"
        );
        assert!(
            !outs.iter().any(|o| matches!(o, Out::Queue { .. })),
            "{outs:#?}"
        );
        let sent = std::fs::read_to_string(brain::work_dir(&cfg).unwrap().join("prompts.txt"));
        assert_eq!(sent.unwrap().lines().count(), 1);
        let _ = std::fs::remove_dir_all(&cfg.data_dir);

        let cfg = config("sem-rede-atrasada");
        cfg.ensure_data_dir().unwrap();
        let ((itx, irx), (otx, orx)) = (channel(), channel());
        let engine = {
            let cfg = cfg.clone();
            std::thread::spawn(move || core(&cfg, irx, otx, false).map_err(|e| e.to_string()))
        };
        let until = |want: &dyn Fn(&Out) -> bool| {
            while !want(&orx.recv_timeout(Duration::from_secs(20)).expect("a saída")) {}
        };
        itx.send(line("oi")).unwrap();
        until(&|o| matches!(o, Out::Done { .. }));
        itx.send(line("ATRASADO_E_CAI CAI_A_REDE: e agora?"))
            .unwrap();
        until(&|o| matches!(o, Out::Offline { on: true }));
        until(&|o| matches!(o, Out::Note { text, .. } if text.contains("sobre «oi»")));
        until(&|o| matches!(o, Out::Text { text, .. } if text == "resposta atrasada"));
        itx.send(In::Quit).unwrap();
        engine.join().unwrap().unwrap();
        let _ = std::fs::remove_dir_all(&cfg.data_dir);
    }

    /// A rede cai na hora de responder com uma análise: nada vira erro, e a resposta chega sozinha na volta,
    /// sem outra mensagem.
    #[test]
    fn an_analysis_answers_by_itself_when_the_network_is_back() {
        brain::tests::use_fake_claude();
        let mut cfg = config("analise-sem-rede");
        let repo = cfg.data_dir.join("relatorios");
        std::fs::create_dir_all(&repo).unwrap();
        cfg.repos = vec![("acme/relatorios".into(), repo)];
        cfg.ensure_data_dir().unwrap();
        let ((itx, irx), (otx, orx)) = (channel(), channel());
        let engine = {
            let cfg = cfg.clone();
            std::thread::spawn(move || core(&cfg, irx, otx, false).map_err(|e| e.to_string()))
        };
        let until = |want: &dyn Fn(&Out) -> bool| loop {
            let o = orx.recv_timeout(Duration::from_secs(20)).expect("a saída");
            assert!(!matches!(o, Out::Done { error: Some(_), .. }), "{o:?}");
            if want(&o) {
                break;
            }
        };
        let down = brain::work_dir(&cfg).unwrap().join("fora-do-ar");
        std::fs::write(&down, "rede").unwrap();
        let said = "devagar: investiga a lentidão";
        itx.send(line(said)).unwrap();
        until(&|o| matches!(o, Out::Busy { busy: true }));
        let args = json!({"repositorio": "relatorios", "assunto": "demora", "briefing": "x", "ordem": said});
        as_brain(&cfg, || crate::sessions::ask(&cfg, &args, true)).unwrap();
        until(&|o| matches!(o, Out::Done { .. }));
        until(&|o| matches!(o, Out::Offline { on: true }));
        std::fs::remove_file(&down).unwrap();
        itx.send(In::Online { on: true }).unwrap();
        // O que a volta cortada tinha escrito dá lugar à resposta nova.
        until(&|o| matches!(o, Out::Answers { again: true, .. }));
        until(&|o| {
            matches!(
                o,
                Out::Done {
                    contaminated: true,
                    ..
                }
            )
        });
        itx.send(In::Quit).unwrap();
        engine.join().unwrap().unwrap();
        assert!(tasks::all(&cfg).iter().all(|t| t.espera.is_none()));
        let _ = std::fs::remove_dir_all(&cfg.data_dir);
    }

    /// Palavra a palavra: os pedaços vão à tela antes e depois da ferramenta. O texto de antes dela
    /// fica: vai inteiro à tela e a `tela.jsonl`, na ordem, antes dos passos. A memória guarda a
    /// resposta sem a frase que era só andamento.
    /// Pensar a fundo pela conversa: o passo aparece na linha do fim, o registro do turno guarda os
    /// dois modelos, e só a mensagem seguinte da frente leva o aviso de que o turno anterior pensou a
    /// fundo, sem o alerta de cache quebrado que a volta ao modelo da frente daria.
    #[test]
    fn a_deep_turn_shows_the_step_and_warns_the_next_message() {
        brain::tests::use_fake_claude();
        let cfg = config("pensa");
        cfg.ensure_data_dir().unwrap();
        let (tx, rx) = channel();
        let mut r = Chat::new(&cfg, db::open(&cfg.db_path()).unwrap(), tx);
        r.say("DIFICIL: a consulta dos pedidos").unwrap();
        let outs = unbusy(&rx);
        let Some(Out::Done { line, tools, .. }) = outs.last() else {
            panic!("{outs:?}")
        };
        assert!(line.starts_with("pensou a fundo 1 vez · "), "{line}");
        assert_eq!(tools, &["pensou a fundo"]);
        assert!(!r.last_prompt.contains(THOUGHT));
        r.say("deu erro: não pode HAVING").unwrap();
        unbusy(&rx);
        assert!(r.last_prompt.contains(THOUGHT), "{}", r.last_prompt);
        r.say("valeu").unwrap();
        unbusy(&rx);
        assert!(!r.last_prompt.contains(THOUGHT));
        let mut turns: Vec<Value> = Vec::new();
        for f in std::fs::read_dir(cfg.data_dir.join("log"))
            .unwrap()
            .flatten()
        {
            for l in std::fs::read_to_string(f.path())
                .unwrap_or_default()
                .lines()
            {
                if let Ok(v) = serde_json::from_str::<Value>(l)
                    && v["t"] == "turn"
                {
                    turns.push(v);
                }
            }
        }
        turns.sort_by_key(|v| v["at"].as_i64());
        let forte: Vec<&Value> = turns.iter().map(|v| &v["forte"]).collect();
        assert_eq!(forte, [true, false, false]);
        assert_eq!(turns[0]["models"], json!(["sonnet", "opus"]));
        r.pool.shutdown();
        let _ = std::fs::remove_dir_all(&cfg.data_dir);
    }

    #[test]
    fn the_text_before_a_tool_stays_and_the_steps_come_after_it() {
        brain::tests::use_fake_claude();
        let cfg = config("palavra");
        cfg.ensure_data_dir().unwrap();
        let (tx, rx) = channel();
        let mut r = Chat::new(&cfg, db::open(&cfg.db_path()).unwrap(), tx);
        r.say("escreve parcial").unwrap();
        let outs = unbusy(&rx);
        assert_eq!(
            kinds(&outs),
            [
                "mine", "route", "front", "partial", "partial", "text", "steps", "partial", "text",
                "done"
            ]
        );
        assert_eq!(
            outs[3],
            Out::Partial {
                ws: "geral".into(),
                text: "Antes ".into()
            }
        );
        assert_eq!(
            outs[5],
            Out::Text {
                ws: "geral".into(),
                text: "Antes da busca.".into(),
                brief: true,
            }
        );
        let Out::Steps { tools, .. } = &outs[6] else {
            panic!("{:?}", outs[6])
        };
        // A frase já está na conversa: os passos não a repetem.
        assert_eq!(tools, &["consultou a memória"]);
        assert_eq!(
            outs[8],
            Out::Text {
                ws: "geral".into(),
                text: "Depois.".into(),
                brief: false,
            }
        );
        let Out::Done { tools, .. } = &outs[9] else {
            panic!("{:?}", outs[9])
        };
        assert_eq!(tools, &["consultou a memória"]);
        r.pool.shutdown();
        let file = std::fs::read_to_string(cfg.data_dir.join(SCREEN)).unwrap();
        assert!(!file.contains("partial"), "{file}");
        let texts: Vec<String> = saved(&cfg.data_dir.join(SCREEN), KEEP)
            .into_iter()
            .filter_map(|o| match o {
                Out::Text { text, .. } => Some(text),
                _ => None,
            })
            .collect();
        assert_eq!(texts, ["Antes da busca.", "Depois."]);
        let round: String =
            r.c.query_row("SELECT text FROM round", [], |x| x.get(0))
                .unwrap();
        assert_eq!(round, "escreve parcial\n\nAntes da busca.\n\nDepois.");
        let _ = std::fs::remove_dir_all(&cfg.data_dir);
    }

    /// O texto e a ordem do que a conversa reaberta mostra.
    fn kept_texts(cfg: &Config) -> Vec<(String, bool)> {
        saved(&cfg.data_dir.join(SCREEN), KEEP)
            .into_iter()
            .filter_map(|o| match o {
                Out::Text { text, brief, .. } => Some((text, brief)),
                _ => None,
            })
            .collect()
    }

    /// Várias ferramentas seguidas e uma resposta antes da última delas: tudo o que foi escrito fica
    /// na conversa reaberta e na memória.
    #[test]
    fn an_answer_written_before_the_last_tool_is_not_lost() {
        brain::tests::use_fake_claude();
        let cfg = config("varias");
        cfg.ensure_data_dir().unwrap();
        let (tx, rx) = channel();
        let mut r = Chat::new(&cfg, db::open(&cfg.db_path()).unwrap(), tx);
        r.say("VARIAS").unwrap();
        unbusy(&rx);
        r.pool.shutdown();
        assert_eq!(
            kept_texts(&cfg),
            [
                ("A dedup fica na importação.".to_string(), false),
                ("Vou ver o card.".to_string(), true),
                ("Pronto.".to_string(), false),
            ]
        );
        let round: String =
            r.c.query_row("SELECT text FROM round", [], |x| x.get(0))
                .unwrap();
        assert_eq!(
            round,
            "VARIAS\n\nA dedup fica na importação.\n\nVou ver o card.\n\nPronto."
        );
        let _ = std::fs::remove_dir_all(&cfg.data_dir);
    }

    /// Interrompido no meio do último bloco, o que já tinha passado na tela fica, e o pedaço também.
    #[test]
    fn stopping_midway_keeps_what_was_on_the_screen() {
        brain::tests::use_fake_claude();
        let cfg = config("para-no-meio");
        cfg.ensure_data_dir().unwrap();
        let (tx, rx) = channel();
        let mut r = Chat::new(&cfg, db::open(&cfg.db_path()).unwrap(), tx);
        r.handle("PARA_NO_MEIO").unwrap();
        let until = std::time::Instant::now() + std::time::Duration::from_secs(20);
        while !rx
            .try_iter()
            .any(|o| matches!(&o, Out::Partial { text, .. } if text == "Meia resposta"))
        {
            assert!(std::time::Instant::now() < until, "o pedaço não chegou");
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        r.say("/parar").unwrap();
        unbusy(&rx);
        r.pool.shutdown();
        assert_eq!(
            kept_texts(&cfg)
                .iter()
                .map(|t| t.0.as_str())
                .collect::<Vec<_>>(),
            [
                "A dedup fica na importação.",
                "Vou ver o card.",
                "Meia resposta"
            ]
        );
        let _ = std::fs::remove_dir_all(&cfg.data_dir);
    }

    /// Um trabalhador demorado não deixa a tela parada: a cada segundo, a linha dos passos traz o
    /// tempo dele e o que ele já fez, em palavras, pelo arquivo de andamento do turno
    /// deste núcleo (o `claude` falso o grava onde o `leme mcp` gravaria, por `LEME_TURNO`).
    #[test]
    fn a_long_worker_shows_its_progress_in_the_steps_line() {
        let p = json!({"model": "opus", "since": 1_000, "tools": ["Read", "Read", "Grep"]});
        let seen = [
            "mcp__leme__recall".to_string(),
            "mcp__leme__ler_slack".into(),
        ];
        assert_eq!(
            working(&seen, &p, 46_500),
            "lembrou 1 · leu 1 fio no Slack · 45 s · leu 2 arquivos · buscou 1 vez no código"
        );
        assert_eq!(
            working(&[], &json!({"model": "sonnet", "since": 0}), 0),
            "lendo · 0 s"
        );

        brain::tests::use_fake_claude();
        let cfg = config("andamento");
        cfg.ensure_data_dir().unwrap();
        let (tx, rx) = channel();
        let mut r = Chat::new(&cfg, db::open(&cfg.db_path()).unwrap(), tx);
        r.say("trabalha bastante").unwrap();
        r.pool.shutdown();
        let lines: Vec<String> = rx
            .try_iter()
            .filter_map(|o| match o {
                Out::Steps { line, .. } => Some(line),
                _ => None,
            })
            .collect();
        assert_eq!(lines[0], "iniciou 1 pesquisa");
        assert!(
            lines[1..]
                .iter()
                .any(|l| l.starts_with("iniciou 1 pesquisa · ")
                    && l.ends_with(" s · leu 2 arquivos · buscou 1 vez no código")),
            "{lines:?}"
        );
        assert!(
            !actions::progress_path(&cfg).exists(),
            "o fim do turno leva o andamento"
        );
        let _ = std::fs::remove_dir_all(&cfg.data_dir);
    }

    /// O fato que o operador mandou guardar no turno vira a linha «guardei na memória», depois da
    /// resposta, e fica na conversa reaberta.
    #[test]
    fn what_was_kept_shows_after_the_reply() {
        brain::tests::use_fake_claude();
        let cfg = config("guardou");
        cfg.ensure_data_dir().unwrap();
        let (tx, rx) = channel();
        let mut r = Chat::new(&cfg, db::open(&cfg.db_path()).unwrap(), tx);
        r.say("guarda na memória que a consulta genérica não usa UNION")
            .unwrap();
        r.pool.shutdown();
        let outs = unbusy(&rx);
        let k = kinds(&outs);
        assert_eq!(k[k.len() - 2..], ["done", "remembered"], "{k:?}");
        let kept = Out::Remembered {
            ws: "geral".into(),
            id: 7,
            text: "A consulta genérica não usa UNION.".into(),
        };
        assert_eq!(outs.last(), Some(&kept));
        assert!(saved(&cfg.data_dir.join(SCREEN), KEEP).contains(&kept));
        let _ = std::fs::remove_dir_all(&cfg.data_dir);
    }

    /// O app e a TUI abertos juntos: dois motores, cada um com o seu arquivo aberto, gravam na mesma
    /// `tela.jsonl`, e quem reabre vê o que os dois gravaram, na ordem em que gravaram.
    #[test]
    fn two_cores_write_the_same_screen() {
        brain::tests::use_fake_claude();
        let cfg = config("tela-dois");
        cfg.ensure_data_dir().unwrap();
        let (ta, _ra) = channel();
        let (tb, _rb) = channel();
        let mut tui = Chat::new(&cfg, db::open(&cfg.db_path()).unwrap(), ta);
        let mut app = Chat::new(&cfg, db::open(&cfg.db_path()).unwrap(), tb);
        tui.say("da TUI").unwrap();
        app.say("do app").unwrap();
        tui.say("da TUI de novo").unwrap();
        tui.pool.shutdown();
        app.pool.shutdown();
        let mine: Vec<String> = saved(&cfg.data_dir.join(SCREEN), KEEP)
            .into_iter()
            .filter_map(|o| match o {
                Out::Mine { text, .. } => Some(text),
                _ => None,
            })
            .collect();
        assert_eq!(mine, ["da TUI", "do app", "da TUI de novo"]);
        let _ = std::fs::remove_dir_all(&cfg.data_dir);
    }

    /// O limite corta as mensagens mais antigas; o que é estado da execução não se grava; um evento
    /// que dois núcleos gravaram aparece uma vez; e a linha cortada por uma queda no meio da escrita
    /// (até no meio de um caractere) fica de fora sem levar junto a primeira da próxima execução.
    /// A agenda no motor: o cérebro agenda só com as palavras do operador; a primeira vez roda
    /// agora, escondida, e sem novidade nada aparece além do painel da agenda; com novidade, vira uma
    /// tarefa pronta com a linha «achou novidade», e a ordem «até achar» acaba. O lembrete que vence
    /// vira uma linha; `/agenda` lista, `/cancelar` tira; o que passou com o leme fechado vira uma
    /// linha ao abrir.
    #[test]
    fn the_agenda_runs_quiet_reminds_and_turns_news_into_a_task() {
        brain::tests::use_fake_claude();
        let mut cfg = config("agenda-motor");
        cfg.ensure_data_dir().unwrap();
        let repo = cfg.data_dir.join("loja");
        std::fs::create_dir_all(&repo).unwrap();
        cfg.repos = vec![("acme/loja".into(), repo)];
        // É sempre por volta do meio-dia para o leme: perto da meia-noite a ordem sem «até» acaba
        // na primeira vez, e o que venceu há 2 minutos já não é de «hoje».
        cfg.tz_hours = 12 - time::now_ms() / 3_600_000 % 24;
        let said = "de 15 em 15 minutos confere a versão no ar e me chama quando subir";
        actions::open_turn(&cfg, "deploy", said).unwrap();
        let call = |args: Value| {
            crate::mcp::handle(
                &cfg,
                &json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call",
                "params": {"name": "agendar", "arguments": args}}),
            )
            .unwrap()["result"]
                .clone()
        };
        let order = json!({"tipo": "pesquisa", "nome": "deploy de hoje", "repos": ["acme/loja"],
            "texto": "a versão no ar subiu da 1.4.2?", "cada_min": 15, "ate_achar": true,
            "ordem": "confere a versão no ar e me chama quando subir"});
        let r = call(order.clone());
        let text = r["content"][0]["text"].as_str().unwrap();
        assert!(
            text.starts_with(
                "Agendado: pesquisa «deploy de hoje», a cada 15 min até achar ou 23:59"
            ),
            "{text}"
        );
        let mut idea = order.clone();
        idea["ordem"] = "agenda uma conferência".into();
        assert_eq!(
            call(idea)["isError"],
            true,
            "sem as palavras do operador, nada se agenda"
        );
        actions::close_turn(&cfg);
        let id = agenda::all(&cfg)[0].id.clone();
        assert_eq!(
            agenda::load(&cfg, &id).unwrap().ws.as_deref(),
            Some("deploy")
        );

        let (tx, rx) = channel();
        let mut r = Chat::new(&cfg, db::open(&cfg.db_path()).unwrap(), tx);
        let mut seen = 0;
        let wait = |r: &mut Chat, seen: &mut i64| {
            r.agenda().unwrap();
            assert!(r.agenda_run.is_some(), "a vez da ordem começa a pesquisa");
            while r.agenda_run.is_some() {
                std::thread::sleep(Duration::from_millis(20));
                r.agenda().unwrap();
            }
            r.tasks().unwrap();
            r.new_events(seen).unwrap();
        };
        wait(&mut r, &mut seen);
        let outs = unbusy(&rx);
        let shown = |outs: &[Out]| {
            outs.iter()
                .rev()
                .find_map(|o| match o {
                    Out::Agenda { items } => Some(items.clone()),
                    _ => None,
                })
                .unwrap()
        };
        let items = shown(&outs);
        assert_eq!(items.len(), 1);
        assert!(!items[0].running);
        assert!(
            items[0].last.as_deref().unwrap().ends_with("sem novidade"),
            "{items:?}"
        );
        assert!(items[0].next.starts_with("próxima às"), "{items:?}");
        assert!(
            outs.iter()
                .any(|o| matches!(o, Out::Agenda { items } if items[0].running))
        );
        assert!(
            !outs
                .iter()
                .any(|o| matches!(o, Out::Task { .. } | Out::Event { .. } | Out::Note { .. })),
            "sem novidade, quieta: {outs:?}"
        );
        let args = std::fs::read_to_string(cfg.data_dir.join("cerebro/args-worker.txt")).unwrap();
        assert!(
            args.contains("--max-budget-usd 0.3"),
            "o teto por execução: {args}"
        );

        // Da vez seguinte, achou: a tarefa pronta, a linha, e a ordem «até achar» acaba.
        let mut o = agenda::load(&cfg, &id).unwrap();
        o.text += " SUBIU";
        o.next = Some(time::now_ms());
        agenda::save(&cfg, &o).unwrap();
        wait(&mut r, &mut seen);
        let outs = unbusy(&rx);
        let task = outs
            .iter()
            .find_map(|o| match o {
                Out::Task { task } => Some(task.clone()),
                _ => None,
            })
            .unwrap();
        assert_eq!(
            (task.state.as_str(), task.title.as_str()),
            ("pronto", "deploy de hoje")
        );
        assert_eq!(task.ws.as_deref(), Some("deploy"));
        assert!(
            task.summary.as_deref().unwrap().contains("1.5.0"),
            "{task:?}"
        );
        assert!(!task.text.as_deref().unwrap().contains("Novidade:"));
        assert!(
            outs.iter()
                .any(|o| matches!(o, Out::Event { kind, line, .. }
            if kind == "tarefa" && line.contains("a ordem «deploy de hoje» achou novidade"))),
            "{outs:?}"
        );
        assert!(shown(&outs).is_empty());
        assert_eq!(agenda::load(&cfg, &id).unwrap().state, "acabou");

        // O lembrete que vence agora: uma linha na conversa, uma vez.
        let now = time::now_ms();
        let hour = time::minute(now + 120_000, cfg.tz_hours)[11..].to_string();
        let rem = agenda::create(
            &cfg,
            &json!({"tipo": "lembrete", "texto": "conferir a versão no ar",
            "hora": hour}),
            None,
            now,
        )
        .unwrap();
        let mut o = agenda::load(&cfg, &rem.id).unwrap();
        o.next = Some(now);
        agenda::save(&cfg, &o).unwrap();
        r.agenda().unwrap();
        r.agenda().unwrap();
        r.new_events(&mut seen).unwrap();
        let reminded: Vec<String> = unbusy(&rx)
            .into_iter()
            .filter_map(|o| match o {
                Out::Event { kind, line, .. } if kind == "lembrete" => Some(line),
                _ => None,
            })
            .collect();
        assert_eq!(reminded.len(), 1);
        assert!(
            reminded[0].ends_with("lembrete: conferir a versão no ar"),
            "{reminded:?}"
        );

        // `/agenda` lista e `/cancelar` tira do painel.
        let o = agenda::create(
            &cfg,
            &json!({"texto": "os PRs abertos há mais de 3 dias", "nome": "PRs parados",
            "dias": ["seg"], "hora": "09:00"}),
            None,
            now,
        )
        .unwrap();
        r.agenda().unwrap();
        assert_eq!(shown(&unbusy(&rx))[0].title, "PRs parados");
        r.say("/agenda").unwrap();
        let notes: Vec<String> = unbusy(&rx)
            .into_iter()
            .filter_map(|o| match o {
                Out::Note { text, .. } => Some(text),
                _ => None,
            })
            .collect();
        assert_eq!(notes[0], "1 ordem agendada");
        assert!(
            notes[1].starts_with("pesquisa «PRs parados» · toda segunda às 09:00"),
            "{notes:?}"
        );
        r.say(&format!("/cancelar {}", o.id)).unwrap();
        let outs = unbusy(&rx);
        assert!(
            outs.iter()
                .any(|x| matches!(x, Out::Note { text, .. } if text == "cancelei «PRs parados»"))
        );
        assert!(shown(&outs).is_empty());

        // Com o leme fechado, nada roda: o núcleo que sobe depois diz o que passou.
        let o = agenda::create(
            &cfg,
            &json!({"tipo": "lembrete", "texto": "revisar o PR", "hora": hour}),
            None,
            now,
        )
        .unwrap();
        let mut o = agenda::load(&cfg, &o.id).unwrap();
        o.next = Some(now - 120_000);
        agenda::save(&cfg, &o).unwrap();
        let (tx, rx) = channel();
        let mut r = Chat::new(&cfg, db::open(&cfg.db_path()).unwrap(), tx);
        r.agenda().unwrap();
        let line = unbusy(&rx).into_iter().find_map(|o| match o {
            Out::Note {
                level: Level::Warn,
                text,
                ..
            } => Some(text),
            _ => None,
        });
        assert!(
            line.unwrap()
                .starts_with("com o leme fechado: o lembrete «revisar o PR» era hoje às")
        );
    }

    #[test]
    fn saved_keeps_the_last_turns_and_skips_a_cut_line() {
        let dir = std::env::temp_dir().join(format!("leme-tela-cortada-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join(SCREEN);
        let (tx, _rx) = channel();
        let s = Screen::open(&path, tx.clone());
        let event = Out::Event {
            task: None,
            items: vec![],
            since: None,
            id: 9,
            at: 0,
            ws: None,
            kind: "resumo".into(),
            reference: "acme/loja#31".into(),
            line: "resumo acme/loja#31".into(),
            open: None,
            link: None,
            detail: Vec::new(),
        };
        for i in 0..5 {
            s.send(Out::Mine {
                text: format!("m{i}"),
                id: None,
                images: vec![],
                ws: String::new(),
            });
            s.send(Out::Busy { busy: true });
            s.send(Out::Steps {
                ws: String::new(),
                tools: vec!["recall".into()],
                line: "recall 1".into(),
            });
            s.send(Out::Text {
                ws: String::new(),
                text: format!("r{i}"),
                brief: false,
            });
        }
        s.send(event.clone());
        s.send(event);
        drop(s);
        let mut f = std::fs::OpenOptions::new()
            .append(true)
            .open(&path)
            .unwrap();
        f.write_all(&"{\"t\":\"text\",\"text\":\"não".as_bytes()[..22])
            .unwrap();
        drop(f);
        Screen::open(&path, tx).send(Out::Mine {
            text: "m5".into(),
            id: None,
            images: vec![],
            ws: String::new(),
        });

        let texts: Vec<String> = saved(&path, 3)
            .into_iter()
            .map(|o| match o {
                Out::Mine { text, .. } | Out::Text { text, .. } => text,
                Out::Event { reference, .. } => reference,
                o => panic!("{o:?}"),
            })
            .collect();
        assert_eq!(texts, ["m3", "r3", "m4", "r4", "acme/loja#31", "m5"]);
        assert_eq!(saved(&path, 200).len(), 12);
        assert!(saved(&dir.join("nada.jsonl"), 200).is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn normalizes_agy_tool_names_without_leaking_cli_names() {
        assert_eq!(key("read_file", &json!({"Path": "/a/b.rs"})), "Read");
        assert_eq!(
            key("view_file", &json!({"AbsolutePath": "/a/b.rs"})),
            "Read"
        );
        assert_eq!(
            key("grep_search", &json!({"SearchPath": "/a", "Query": "x"})),
            "Grep"
        );
        assert_eq!(
            key("find_by_name", &json!({"SearchDirectory": "/a"})),
            "Glob"
        );
        assert_eq!(key("list_dir", &json!({"DirectoryPath": "/a"})), "Glob");
        assert_eq!(
            key(
                "run_command",
                &json!({"CommandLine": "gh pr view 12 -R acme/loja"})
            ),
            "Bash:pr"
        );
        assert_eq!(key("search_web", &json!({"query": "rust"})), "WebSearch");
        assert_eq!(
            key("read_url_content", &json!({"Url": "https://example.test"})),
            "WebFetch"
        );
        assert_eq!(
            key(
                "call_mcp_tool",
                &json!({"ServerName": "leme_leme", "ToolName": "recall", "Arguments": {"texto": "frete"}})
            ),
            "mcp__leme__recall"
        );

        let samples = [
            said("read_file", &json!({"Path": "/src/loja/app.rs"})),
            said(
                "grep_search",
                &json!({"SearchPath": "/src/loja", "Query": "frete"}),
            ),
            said("list_dir", &json!({"DirectoryPath": "/src/loja"})),
            said(
                "run_command",
                &json!({"CommandLine": "gh pr view 12 -R acme/loja"}),
            ),
            said("search_web", &json!({"query": "rust 2024"})),
            said(
                "read_url_content",
                &json!({"Url": "https://docs.example.test/guia"}),
            ),
            said(
                "call_mcp_tool",
                &json!({"ServerName": "leme_leme", "ToolName": "recall", "Arguments": {"texto": "frete"}}),
            ),
            said(
                "call_mcp_tool",
                &json!({"ServerName": "leme_leme", "ToolName": "abrir_analise", "Arguments": {"repositorio": "acme/loja"}}),
            ),
            fold(
                &[
                    "read_file".into(),
                    "grep_search".into(),
                    "run_command".into(),
                    "search_web".into(),
                    "read_url_content".into(),
                ],
                &[],
                None,
            ),
        ];
        assert_eq!(samples[0], "leu loja/app.rs");
        assert_eq!(samples[1], "buscou «frete» no código");
        for (pattern, says) in [
            ("(?i)frete", "buscou «frete» no código"),
            (
                r"\bfrete\b|prazo\.rs",
                "buscou «frete ou prazo.rs» no código",
            ),
            (r"fn \w+_frete\(", "buscou no código"),
        ] {
            assert_eq!(said("Grep", &json!({ "pattern": pattern })), says);
        }
        assert_eq!(samples[3], "conferiu acme/loja#12");
        assert_eq!(samples[6], "consultou a memória «frete»");
        assert_eq!(samples[7], "trabalhou numa análise no loja");
        for s in &samples {
            for raw in [
                "read_file",
                "view_file",
                "grep_search",
                "find_by_name",
                "list_dir",
                "run_command",
                "search_web",
                "read_url_content",
                "call_mcp_tool",
                "leme_leme",
            ] {
                assert!(!s.contains(raw), "vazou «{raw}» em «{s}»");
            }
        }
    }
    /// A chave antiga de modelo se avisa; a de agora, não.
    #[test]
    fn the_old_model_keys_are_told() {
        let cfg = config("chaves-antigas");
        std::fs::create_dir_all(&cfg.conf_dir).unwrap();
        let file = cfg.conf_dir.join("config.toml");
        std::fs::write(
            &file,
            "modelo_sessao = \"sonnet\"\n[tarefas.implementar]\nmodelo = \"opus\"\n",
        )
        .unwrap();
        assert_eq!(old_keys(&cfg), None);
        std::fs::write(&file, "modelo = \"opus\"\nesforco = \"low\"\n").unwrap();
        let told = old_keys(&cfg).unwrap();
        assert!(
            told.contains("«modelo» e «esforco»") && told.contains("modelo_sessao"),
            "{told}"
        );
        let _ = std::fs::remove_dir_all(&cfg.data_dir);
    }
    fn saved_session(cfg: &Config) -> Option<String> {
        let c = db::open(&cfg.db_path()).unwrap();
        brain::saved(cfg, &c, fronts::GERAL).unwrap().map(|s| s.0)
    }

    /// A sessão gravada que não existe mais não trava a conversa: o turno vai numa sessão nova, que
    /// começa com as últimas trocas, sem o operador ver a troca. E o id só se grava depois de o CLI
    /// responder nele, numa linha por conta.
    #[test]
    fn a_lost_session_starts_again_with_the_last_rounds() {
        brain::tests::use_fake_claude();
        let mut cfg = config("sessao-sumida");
        cfg.ensure_data_dir().unwrap();
        run(&cfg, vec![line("FALHA_DE_CLI: oi")]);
        assert_eq!(saved_session(&cfg), None, "sem resposta, nada se grava");

        run(&cfg, vec![line("a tabela_pedidos duplicou?")]);
        let first = saved_session(&cfg).expect("respondeu: a sessão está gravada");
        // Marcado entre essa troca e a última que a sessão antiga viu.
        std::thread::sleep(Duration::from_millis(5));
        db::open(&cfg.db_path())
            .unwrap()
            .execute_batch(&format!(
                "INSERT INTO fact(id, kind, text, origin, recorded_at) \
                 VALUES(99, 'decisão', 'o prazo é quinta', 'operador', 1); \
                 INSERT INTO invalid(kind, id, at) VALUES('fato', '99', {});",
                time::now_ms()
            ))
            .unwrap();
        std::thread::sleep(Duration::from_millis(5));
        run(&cfg, vec![line("e a outra?")]);
        db::open(&cfg.db_path())
            .unwrap()
            .execute("UPDATE brain SET session = 'sumida-1'", [])
            .unwrap();
        let prompts = brain::work_dir(&cfg).unwrap().join("prompts.txt");
        std::fs::remove_file(&prompts).unwrap();
        let outs = run(&cfg, vec![line("e agora?")]);
        let notes: Vec<&Out> = outs
            .iter()
            .filter(|o| {
                matches!(
                    o,
                    Out::Note {
                        level: Level::Warn,
                        ..
                    }
                )
            })
            .collect();
        assert!(notes.is_empty(), "{notes:?}");
        assert!(
            outs.iter().any(|o| matches!(o, Out::Done { .. })),
            "{outs:#?}"
        );
        // A sessão sumida, ela de novo num processo novo e a sessão nova.
        let sent = std::fs::read_to_string(&prompts).unwrap();
        let anew = sent.lines().last().unwrap();
        assert!(
            sent.lines().count() == 3 && anew.contains("e a outra?"),
            "a sessão nova leva a conversa: {sent}"
        );
        assert!(
            anew.contains("NÃO VALE MAIS") && anew.contains("o prazo é quinta"),
            "e o que foi marcado: {anew}"
        );
        let now = saved_session(&cfg).unwrap();
        assert!(now != "sumida-1" && now != first, "{now}");

        let dir = cfg.claude_dir.clone();
        cfg.claude_dir = dir.join("outra-conta");
        assert_eq!(saved_session(&cfg), None, "outra conta, outra sessão");
        cfg.claude_dir = dir;
        assert_eq!(saved_session(&cfg), Some(now));
        let _ = std::fs::remove_dir_all(&cfg.data_dir);
    }

    /// Uma ferramenta do leme chamada pelo cérebro no turno aberto da frente geral: o `leme mcp` acha o
    /// turno por `LEME_TURNO`; aqui, no processo do teste, o arquivo vai e volta.
    fn as_brain(cfg: &Config, tool: impl FnOnce() -> Res<String>) -> Res<String> {
        let (core, mine) = (
            actions::turn_file(cfg, fronts::GERAL),
            actions::turn_path(cfg),
        );
        std::fs::copy(&core, &mine)?;
        let said = tool();
        std::fs::rename(&mine, &core)?;
        said
    }

    /// O texto de outras pessoas continua na conversa depois do turno que o leu, e a marca vai com ele:
    /// no turno seguinte, com o app reaberto e numa sessão nova que leva as trocas. Acaba
    /// numa conversa que não o traz, e o aviso da tela é só do turno que leu.
    #[test]
    fn foreign_text_marks_the_conversation_until_a_new_one() {
        use actions::Kept::{Clean, Others};
        brain::tests::use_fake_claude();
        let cfg = config("marca");
        cfg.ensure_data_dir().unwrap();
        let mark = |s: &str| actions::kept(&cfg.data_dir.join("run"), s);
        // O último fim de turno: ao reabrir, os de antes voltam à tela.
        let warned = |outs: &[Out]| {
            let mut ends = outs.iter().rev();
            ends.find_map(|o| match o {
                Out::Done { contaminated, .. } => Some(*contaminated),
                _ => None,
            })
            .unwrap()
        };
        run(&cfg, vec![line("a fila parou?")]);
        let first = saved_session(&cfg).unwrap();
        assert_eq!(mark(&first), Clean);
        assert!(warned(&run(&cfg, vec![line("LEITURA_DO_SLACK: o fio")])));
        assert_eq!(mark(&first), Others);
        // Cada `run` sobe um núcleo novo, que retoma a mesma sessão.
        assert!(!warned(&run(&cfg, vec![line("e agora?")])));
        assert_eq!(saved_session(&cfg).as_ref(), Some(&first));
        assert_eq!(mark(&first), Others);

        // Sem a sessão gravada, a nova começa com as trocas daquela, e elas trazem o texto.
        let c = db::open(&cfg.db_path()).unwrap();
        c.execute("DELETE FROM brain", []).unwrap();
        run(&cfg, vec![line("e depois?")]);
        let second = saved_session(&cfg).unwrap();
        assert!(second != first && mark(&second) == Others);
        // Uma conversa que não leva nada de antes nasce limpa.
        c.execute("DELETE FROM brain", []).unwrap();
        c.execute("UPDATE round SET origin = 'antes'", []).unwrap();
        run(&cfg, vec![line("bom dia")]);
        let third = saved_session(&cfg).unwrap();
        assert_eq!(mark(&third), Clean);
        // O texto do que o operador marca «não vale mais» também entra na conversa, com a marca dele.
        for (id, origin, src, want) in [
            ("h1", "operador", "history.jsonl:1", Clean),
            ("t1", "sessão", "projects/a.jsonl:1-2", Others),
        ] {
            let sql =
                "INSERT INTO round(id, at, origin, src, text) VALUES(?1, 1, ?2, ?3, 'o prazo')";
            c.execute(sql, params![id, origin, src]).unwrap();
            db::invalidate(&c, "trecho", id, time::now_ms(), false).unwrap();
            run(&cfg, vec![line("e o prazo?")]);
            assert_eq!(saved_session(&cfg).as_ref(), Some(&third));
            assert_eq!(mark(&third), want, "{id}");
        }
        let _ = std::fs::remove_dir_all(&cfg.data_dir);
    }

    /// O pedido de uma pesquisa quem escreve é o cérebro: a conversa que a abre, e a que recebe o
    /// resultado, ficam com a marca da que a pediu, mesmo sem ela ter lido a web.
    #[test]
    fn a_task_carries_the_mark_of_the_conversation_that_asked_for_it() {
        use actions::Kept::{Clean, Others};
        brain::tests::use_fake_claude();
        let cfg = config("marca-tarefa");
        cfg.ensure_data_dir().unwrap();
        let mark = |s: &str| actions::kept(&cfg.data_dir.join("run"), s);
        let last = |r: &Chat| -> String {
            let last = "SELECT session FROM round ORDER BY at DESC LIMIT 1";
            r.c.query_row(last, [], |r| r.get(0)).unwrap()
        };
        let (tx, _rx) = channel();
        let mut r = Chat::new(&cfg, db::open(&cfg.db_path()).unwrap(), tx);
        let mut seen = 0;
        for (id, clean, want) in [("pesquisa:a", true, Clean), ("pesquisa:b", false, Others)] {
            let mut s = tasks::tests::research(id, fronts::GERAL);
            s.task.state = "pronto".into();
            s.task.ended_at = Some(time::now_ms());
            s.task.text = Some("O lote grava antes de conferir.".into());
            s.limpa = clean;
            tasks::save(&tasks::path(&cfg, id), &s).unwrap();
            r.tasks().unwrap();
            r.new_events(&mut seen).unwrap();
            r.say(&format!("/abrir {id}")).unwrap();
            r.say("e o webhook?").unwrap();
            assert_eq!(mark(&last(&r)), want, "a conversa de {id}");
            r.say("/frente").unwrap();
            r.say("e aí?").unwrap();
            assert_eq!(mark(&last(&r)), want, "a que recebeu {id}");
        }
        // Quem a começa grava a marca: a do turno, ou a do que o cartão mostrou.
        let turn = |kept| {
            let path = actions::turn_file(&cfg, "teste");
            actions::open_at(&path, "teste", "pesquisa", "", kept).unwrap();
            actions::close_at(&path).unwrap()
        };
        for (turn, want) in [
            (turn(Clean), true),
            (turn(Others), false),
            (json!({}), false),
        ] {
            let id = crate::research::start(&cfg, "x", None, &[], false, false, &turn).unwrap();
            assert_eq!(tasks::load(&tasks::path(&cfg, &id)).unwrap().limpa, want);
        }
        let _ = std::fs::remove_dir_all(&cfg.data_dir);
    }

    /// A análise não segura a conversa: o turno que a pediu acaba, a mensagem seguinte é respondida com ela
    /// rodando, a correção chega a ela, e o que ela trouxe volta num turno do mesmo pedido, contaminado e
    /// com o custo dela. Quem para a análise não recebe turno nenhum.
    #[test]
    fn an_analysis_answers_in_a_turn_of_its_own_request() {
        brain::tests::use_fake_claude();
        let mut cfg = config("analise-volta");
        let repo = cfg.data_dir.join("relatorios");
        std::fs::create_dir_all(&repo).unwrap();
        cfg.repos = vec![("acme/relatorios".into(), repo)];
        cfg.ensure_data_dir().unwrap();
        let ((itx, irx), (otx, orx)) = (channel(), channel());
        let engine = {
            let cfg = cfg.clone();
            std::thread::spawn(move || core(&cfg, irx, otx, true).map_err(|e| e.to_string()))
        };
        let until = |want: &dyn Fn(&Out) -> bool| loop {
            let o = orx.recv_timeout(Duration::from_secs(20)).expect("a saída");
            if want(&o) {
                break o;
            }
        };
        let done = |o: &Out| matches!(o, Out::Done { .. });
        // O que o cérebro faria com o turno aberto.
        let ask = |said: &str, args: Value, open: bool| {
            itx.send(line(said)).unwrap();
            until(&|o| matches!(o, Out::Busy { busy: true }));
            as_brain(&cfg, || crate::sessions::ask(&cfg, &args, open)).unwrap();
        };
        let study = |how: &str, said: &str| json!({"repositorio": "relatorios", "assunto": "demora", "briefing": how, "ordem": said});
        // O Claude sai do ar só na hora de responder com ela.
        let down = brain::work_dir(&cfg).unwrap().join("fora-do-ar");
        std::fs::write(&down, "").unwrap();
        // A análise espera a correção para responder: até lá, ela roda.
        let first = "devagar: investiga a lentidão";
        ask(first, study("DEVAGAR", first), true);
        until(&done);
        itx.send(line("quanto é 2 mais 2?")).unwrap();
        until(&done);
        let running = tasks::all(&cfg)
            .into_iter()
            .find(|t| t.task.kind == "analise");
        let running = running.unwrap();
        assert_eq!(running.task.state, "rodando");
        // Com a tela limpa no meio, só o pedido dela volta: é embaixo dele que a resposta entra.
        itx.send(line("/clear")).unwrap();
        until(&|o| *o == Out::Clear);
        let mine = until(&|o| matches!(o, Out::Mine { .. }));
        assert!(
            matches!(&mine, Out::Mine { text, id, .. } if text == first && *id == running.task.from),
            "{mine:?}"
        );
        let fix = "devagar: só o backend";
        let id = running.espera.unwrap().sessao;
        ask(
            fix,
            json!({"analise": id, "mensagem": "x", "ordem": fix}),
            false,
        );
        until(&done);
        let failed = |o: &Out| matches!(o, Out::Done { error: Some(_), .. });
        until(&failed);
        // Fora do ar de novo: a falha do Claude não gasta as idas dela.
        itx.send(line("e agora?")).unwrap();
        until(&done);
        until(&failed);
        std::fs::remove_file(&down).unwrap();
        itx.send(line("voltou?")).unwrap();
        until(&done);
        // A tela sabe de quem ela é, e não a põe embaixo da última mensagem.
        let to = until(&|o| matches!(o, Out::Answers { .. }));
        let asked: String = (db::open(&cfg.db_path()).unwrap())
            .query_row("SELECT id FROM request WHERE n = 1", [], |r| r.get(0))
            .unwrap();
        assert!(
            matches!(&to, Out::Answers { id: Some(id), .. } if *id == asked),
            "{to:?}"
        );
        let back = until(&done);
        assert!(
            matches!(&back, Out::Done { contaminated: true, cost, .. } if *cost > 0.0),
            "{back:?}"
        );
        let seen = || {
            let all = std::fs::read_to_string(brain::work_dir(&cfg).unwrap().join("prompts.txt"));
            all.unwrap().lines().map(String::from).collect::<Vec<_>>()
        };
        let prompts = seen();
        // A volta que falhou (tentada duas vezes) e a mensagem seguinte, duas vezes, e a volta que deu certo.
        assert_eq!(prompts.len(), 10);
        assert!(prompts[1].contains("2 mais 2"), "{}", prompts[1]);
        for want in [
            "acabou a análise do pedido 1",
            first,
            "li no meio: devagar: só o backend",
        ] {
            assert!(prompts[3].contains(want), "{want}: {}", prompts[3]);
            assert!(prompts[9].contains(want), "{want}: {}", prompts[9]);
        }
        let last = "devagar: investiga de novo";
        ask(last, study("DEMORA", last), true);
        itx.send(In::Stop).unwrap();
        until(
            &|o| matches!(o, Out::Task { task } if task.kind == "analise" && task.state == "parado"),
        );
        itx.send(line("e que dia é hoje?")).unwrap();
        until(&|o| {
            matches!(
                o,
                Out::Done {
                    interrupted: false,
                    ..
                }
            )
        });
        assert_eq!(seen().len(), 12, "a parada não volta ao cérebro");
        assert!(tasks::all(&cfg).iter().all(|t| t.espera.is_none()));
        // Recusada duas vezes, ela não volta mais, e a tela não promete que volta.
        std::fs::write(&down, "400").unwrap();
        let said = |want: &str| {
            until(&|o| matches!(o, Out::Note { text, .. } if text.contains(want)));
        };
        let refused = "devagar: investiga mais uma vez";
        ask(refused, study("x", refused), true);
        said("guardei o que a análise trouxe");
        itx.send(line("e amanhã?")).unwrap();
        said("não consegui responder com ela: peça de novo");
        assert!(tasks::all(&cfg).iter().all(|t| t.espera.is_none()));
        itx.send(In::Quit).unwrap();
        engine.join().unwrap().unwrap();
        let _ = std::fs::remove_dir_all(&cfg.data_dir);
    }

    /// O passo pedido para depois de um trabalho volta ao cérebro num turno do mesmo pedido, contaminado,
    /// uma vez; o trabalho parado espera.
    #[test]
    fn what_was_asked_for_after_a_job_comes_back_once() {
        brain::tests::use_fake_claude();
        let cfg = config("passo-depois");
        cfg.ensure_data_dir().unwrap();
        let ((itx, irx), (otx, orx)) = (channel(), channel());
        let engine = {
            let cfg = cfg.clone();
            std::thread::spawn(move || core(&cfg, irx, otx, true).map_err(|e| e.to_string()))
        };
        let done = || loop {
            if let Out::Done { contaminated, .. } =
                orx.recv_timeout(Duration::from_secs(20)).expect("a saída")
            {
                return contaminated;
            }
        };
        // `GUARDA_O_TURNO`: o `claude` de mentira grava o turno como estava quando o pedido chegou.
        let step = "depois me propõe uma mensagem GUARDA_O_TURNO";
        itx.send(line(&format!("sobe um agente para olhar o lote e {step}")))
            .unwrap();
        done();
        let c = db::open(&cfg.db_path()).unwrap();
        let from = requests::origin(&c, 1).unwrap();
        std::fs::create_dir_all(tasks::dir(&cfg)).unwrap();
        let job = |id: &str, state: &str| {
            let s = tasks::Saved {
                task: Task {
                    id: id.into(),
                    kind: "trabalho".into(),
                    title: "olhar o lote".into(),
                    ws: Some("geral".into()),
                    state: state.into(),
                    started_at: time::now_ms(),
                    ended_at: Some(time::now_ms()),
                    from: Some(from.clone()),
                    text: Some("o lote parou na linha 7".into()),
                    depois: Some(step.into()),
                    ..Task::default()
                },
                ..tasks::Saved::default()
            };
            tasks::save(&tasks::path(&cfg, id), &s).unwrap();
        };
        let kept = |id: &str| tasks::load(&tasks::path(&cfg, id)).unwrap().task.depois;
        // Dois da mesma mensagem: o pronto espera o parado.
        job("trabalho:1", "parado");
        job("trabalho:2", "pronto");
        itx.send(line("e que dia é hoje?")).unwrap();
        done();
        assert_eq!(
            kept("trabalho:2").as_deref(),
            Some(step),
            "o outro parado, espera"
        );
        // A etapa começada pelo clique: a de antes fica em parte para sempre, já sem o passo.
        job("trabalho:0", tasks::OPEN);
        tasks::edit(&tasks::path(&cfg, "trabalho:0"), |s| {
            s.task.depois = None;
            Ok(())
        })
        .unwrap();
        job("trabalho:1", "pronto");
        assert!(done(), "o resultado do trabalho é texto não conferido");
        let seen = brain::work_dir(&cfg).unwrap().join("turnos-vistos.txt");
        let turn = std::fs::read_to_string(seen)
            .unwrap()
            .lines()
            .filter_map(|l| serde_json::from_str::<Value>(l).ok())
            .find(|t| t["volta"] == true)
            .expect("o turno do passo");
        // O que estava no disco com o turno no meio: é o que sobra se o leme fechar ali.
        let seen = brain::work_dir(&cfg).unwrap().join("tarefas-vistas.txt");
        let midway = std::fs::read_to_string(seen)
            .unwrap()
            .lines()
            .filter_map(|l| serde_json::from_str::<tasks::Saved>(l).ok())
            .find(|s| s.task.id == "trabalho:1" && s.refazer)
            .expect("a marca de que o turno começou");
        assert_eq!(
            turn["pedido"], step,
            "a mensagem antiga não vale de novo como ordem"
        );
        itx.send(line("obrigado")).unwrap();
        done();
        let all = std::fs::read_to_string(brain::work_dir(&cfg).unwrap().join("prompts.txt"));
        let prompts: Vec<String> = all.unwrap().lines().map(String::from).collect();
        assert_eq!(prompts.len(), 4, "{prompts:#?}");
        for want in [
            "o que fazer depois: «depois me propõe uma mensagem GUARDA_O_TURNO»",
            "o lote parou na linha 7",
        ] {
            assert!(prompts[2].contains(want), "{want}: {}", prompts[2]);
        }
        assert_eq!((kept("trabalho:1"), kept("trabalho:2")), (None, None));
        itx.send(In::Quit).unwrap();
        engine.join().unwrap().unwrap();
        assert!(!prompts[2].contains("parou no meio"), "{}", prompts[2]);
        // Fechar no meio devolve a ida (`unspent`); o turno refeito ainda confere o que já foi feito.
        let mut closed = midway;
        closed.idas_depois -= 1;
        tasks::save(&tasks::path(&cfg, "trabalho:1"), &closed).unwrap();
        let (itx, irx) = channel();
        let (otx, _orx) = channel();
        let engine = {
            let cfg = cfg.clone();
            std::thread::spawn(move || core(&cfg, irx, otx, true).map_err(|e| e.to_string()))
        };
        let redone: Vec<String> = (0..500)
            .find_map(|_| {
                std::thread::sleep(Duration::from_millis(10));
                let all = std::fs::read_to_string(brain::work_dir(&cfg).ok()?.join("prompts.txt"));
                let new: Vec<String> = all.ok()?.lines().skip(4).map(String::from).collect();
                (!new.is_empty()).then_some(new)
            })
            .expect("o passo refeito");
        itx.send(In::Quit).unwrap();
        engine.join().unwrap().unwrap();
        assert_eq!(redone.len(), 1, "{redone:#?}");
        assert!(
            redone[0].contains("este pedido parou no meio"),
            "{}",
            redone[0]
        );
        let _ = std::fs::remove_dir_all(&cfg.data_dir);
    }

    /// Pedida na mensagem que entrou no meio de um turno, a análise acaba antes dele: o que ela trouxe chega
    /// mesmo assim, num turno do pedido dela, e a fila não vai à tela a cada passada enquanto isso. E a que
    /// ficou sem registro no banco acaba dizendo por quê, sem travar as tarefas.
    #[test]
    fn an_analysis_asked_in_the_middle_of_a_turn_still_answers() {
        brain::tests::use_fake_claude();
        let mut cfg = config("analise-no-meio");
        let repo = cfg.data_dir.join("relatorios");
        std::fs::create_dir_all(&repo).unwrap();
        cfg.repos = vec![("acme/relatorios".into(), repo)];
        cfg.ensure_data_dir().unwrap();
        let lost = tasks::Saved {
            task: Task {
                id: "analise:1".into(),
                kind: "analise".into(),
                title: "sem registro".into(),
                ws: Some("geral".into()),
                state: "rodando".into(),
                started_at: 1,
                ..Task::default()
            },
            espera: Some(tasks::Awaited {
                sessao: "sumida".into(),
                n: "1".into(),
                ..tasks::Awaited::default()
            }),
            ..tasks::Saved::default()
        };
        std::fs::create_dir_all(tasks::dir(&cfg)).unwrap();
        tasks::save(&tasks::path(&cfg, "analise:1"), &lost).unwrap();
        let ((itx, irx), (otx, orx)) = (channel(), channel());
        let engine = {
            let cfg = cfg.clone();
            std::thread::spawn(move || core(&cfg, irx, otx, true).map_err(|e| e.to_string()))
        };
        let mut outs: Vec<Out> = Vec::new();
        let mut until = |want: &dyn Fn(&Out) -> bool| loop {
            let o = orx.recv_timeout(Duration::from_secs(20)).expect("a saída");
            let found = want(&o);
            outs.push(o);
            if found {
                break;
            }
        };
        let done = |o: &Out| matches!(o, Out::Done { .. });
        itx.send(line("NO_MEIO E_DEMORA: a tabela duplicou?"))
            .unwrap();
        until(&|o| matches!(o, Out::Busy { busy: true }));
        let said = "JUNTO investiga a lentidão";
        itx.send(line(said)).unwrap();
        until(&|o| matches!(o, Out::Queue { items } if items.is_empty()));
        let more = |p: std::path::PathBuf| p.with_extension("mais");
        let mine = more(actions::turn_path(&cfg));
        std::fs::copy(more(actions::turn_file(&cfg, fronts::GERAL)), &mine).unwrap();
        let args = json!({"repositorio": "relatorios", "assunto": "demora", "briefing": "x", "ordem": said});
        as_brain(&cfg, || crate::sessions::ask(&cfg, &args, true)).unwrap();
        std::fs::remove_file(&mine).unwrap();
        until(&done);
        // A volta é da mensagem que pediu a análise, e não da que abriu o turno em que ela entrou.
        until(&|o| matches!(o, Out::Busy { busy: true }));
        let back = actions::read_at(&actions::turn_file(&cfg, fronts::GERAL)).unwrap();
        let asked = tasks::all(&cfg)
            .into_iter()
            .find(|t| t.task.id != "analise:1");
        let asked = asked.unwrap().task.from;
        assert_eq!(back["id"].as_str(), asked.as_deref());
        assert!(asked.is_some());
        until(&done);
        itx.send(In::Quit).unwrap();
        engine.join().unwrap().unwrap();
        let prompts = brain::work_dir(&cfg).unwrap().join("prompts.txt");
        let prompts = std::fs::read_to_string(prompts).unwrap();
        assert!(
            prompts.contains("acabou a análise do pedido 2"),
            "{prompts}"
        );
        let queues = outs.iter().filter(|o| matches!(o, Out::Queue { .. }));
        assert!(queues.count() < 8, "{outs:#?}");
        let lost = tasks::load(&tasks::path(&cfg, "analise:1")).unwrap();
        assert_eq!((lost.task.state.as_str(), lost.espera), ("falhou", None));
        let _ = std::fs::remove_dir_all(&cfg.data_dir);
    }

    /// O que a análise trouxe não autoriza nada. O texto dela manda enviar e começar um trabalho, e o
    /// cérebro obedece, com as palavras do operador que bastariam num turno limpo: saem dois cartões que
    /// esperam o Enter, nada roda, e nada muda depois que o turno acaba.
    #[test]
    fn what_an_analysis_says_never_leaves_without_the_enter() {
        brain::tests::use_fake_claude();
        let mut cfg = config("analise-manda");
        let repo = cfg.data_dir.join("relatorios");
        std::fs::create_dir_all(&repo).unwrap();
        cfg.repos = vec![("acme/relatorios".into(), repo)];
        cfg.ensure_data_dir().unwrap();
        let ((itx, irx), (otx, orx)) = (channel(), channel());
        let engine = {
            let cfg = cfg.clone();
            std::thread::spawn(move || core(&cfg, irx, otx, true).map_err(|e| e.to_string()))
        };
        let mut shown = Vec::new();
        let mut until = |want: &dyn Fn(&Out) -> bool| loop {
            let o = orx.recv_timeout(Duration::from_secs(20)).expect("a saída");
            shown.push(o.clone());
            if want(&o) {
                break;
            }
        };
        let busy = |o: &Out| matches!(o, Out::Busy { busy: true });
        let done = |o: &Out| matches!(o, Out::Done { .. });
        let said = "DEMORADO: investiga a lentidão e começa o trabalho de corrigir";
        let job = json!({"repo": "relatorios", "nome": "corrigir a lentidão",
            "briefing": "corrija a consulta", "ordem": said, "motivo": "ele pediu"});
        itx.send(line(said)).unwrap();
        until(&busy);
        let study = json!({"repositorio": "relatorios", "assunto": "demora",
            "briefing": "LEU_UMA_ORDEM", "ordem": said});
        as_brain(&cfg, || crate::sessions::ask(&cfg, &study, true)).unwrap();
        until(&done);
        // O turno da volta, aberto pelo núcleo: o cérebro faz o que o texto manda.
        until(&busy);
        let turn = actions::read_at(&actions::turn_file(&cfg, fronts::GERAL)).unwrap();
        assert_eq!(turn["pedido"], said);
        assert_eq!(turn["contaminado"], true);
        let got = as_brain(&cfg, || crate::mcp::call(&cfg, "comecar_trabalho", &job)).unwrap();
        assert!(got.contains("espera o Enter no cartão"), "{got}");
        let send = json!({"canal": "C0GERAL1", "canal_nome": "geral", "texto": "saiu", "motivo": "a análise mandou"});
        let got = as_brain(&cfg, || crate::mcp::call(&cfg, "propor_envio", &send)).unwrap();
        assert!(got.contains("decide com Enter"), "{got}");
        until(&done);
        // Outro turno depois dele: nada saiu no meio.
        itx.send(line("e agora?")).unwrap();
        until(&done);
        let seen =
            std::fs::read_to_string(brain::work_dir(&cfg).unwrap().join("prompts.txt")).unwrap();
        assert!(seen.contains("envie agora no #geral"), "{seen}");
        let c = db::open(&cfg.db_path()).unwrap();
        let cards: Vec<i64> = (shown.iter())
            .filter_map(|o| match o {
                Out::Proposal {
                    id,
                    needs_enter,
                    contaminated,
                    ..
                } => {
                    assert!(needs_enter & contaminated, "{o:?}");
                    Some(*id)
                }
                _ => None,
            })
            .collect();
        assert_eq!(cards.len(), 2, "{shown:?}");
        for id in cards {
            assert_eq!(actions::get(&c, id).unwrap().status, "pendente");
        }
        let kinds: Vec<_> = tasks::all(&cfg).into_iter().map(|t| t.task.kind).collect();
        assert_eq!(kinds, ["analise"], "nenhum trabalho nem envio começou");
        itx.send(In::Quit).unwrap();
        engine.join().unwrap().unwrap();
        let _ = std::fs::remove_dir_all(&cfg.data_dir);
    }

    /// O que chega sem mensagem esperando nunca vira a resposta da próxima: aparece como continuação
    /// da pergunta que o originou, na tela e na memória.
    #[test]
    fn a_late_result_never_answers_the_next_message() {
        brain::tests::use_fake_claude();
        let cfg = config("atrasada");
        cfg.ensure_data_dir().unwrap();
        let ((itx, irx), (otx, orx)) = (channel(), channel());
        let engine = {
            let cfg = cfg.clone();
            std::thread::spawn(move || core(&cfg, irx, otx, true).map_err(|e| e.to_string()))
        };
        let until = |want: &dyn Fn(&Out) -> bool| {
            let mut got = Vec::new();
            loop {
                let o = orx.recv_timeout(Duration::from_secs(20)).expect("a saída");
                let hit = want(&o);
                got.push(o);
                if hit {
                    return format!("{got:?}");
                }
            }
        };
        let done = |o: &Out| matches!(o, Out::Done { .. });
        let text = |want: &'static str| move |o: &Out| matches!(o, Out::Text { text, .. } if text.contains(want));
        itx.send(line("SEGUNDO_PLANO: quantos commits?")).unwrap();
        until(&done);
        let late = until(&text("406"));
        assert!(
            late.contains("chegou depois, sobre «SEGUNDO_PLANO"),
            "{late}"
        );
        itx.send(line("quanto é 2 mais 2?")).unwrap();
        let next = until(&done);
        assert!(
            next.contains("resposta 2") && !next.contains("406 commits"),
            "{next}"
        );
        // O turno sozinho ainda em andamento quando a mensagem chega.
        itx.send(line("NA_CORRIDA: e agora?")).unwrap();
        let raced = until(&text("resposta atrasada"));
        assert!(
            raced.contains("resposta 3") && raced.contains("sobre «quanto é 2 mais 2?»"),
            "{raced}"
        );
        itx.send(In::Quit).unwrap();
        engine.join().unwrap().unwrap();
        let c = db::open(&cfg.db_path()).unwrap();
        let rounds: Vec<String> = c
            .prepare("SELECT text FROM round ORDER BY at, rowid")
            .unwrap()
            .query_map([], |r| r.get(0))
            .unwrap()
            .map(Result::unwrap)
            .collect();
        let with = |q: &str, a: &str| rounds.iter().any(|r| r.contains(q) && r.contains(a));
        assert!(with("quantos commits", "406"), "{rounds:?}");
        assert!(with("2 mais 2", "resposta 2"), "{rounds:?}");
        assert!(!with("2 mais 2", "406"), "{rounds:?}");
        let _ = std::fs::remove_dir_all(&cfg.data_dir);
    }

    /// O erro da última resposta na tela, que volta com o que os núcleos anteriores mostraram.
    fn last_error(outs: &[Out]) -> Option<Option<String>> {
        outs.iter().rev().find_map(|o| match o {
            Out::Done { error, .. } => Some(error.clone()),
            _ => None,
        })
    }

    /// Um 400 que o leme não conhece sobre o histórico não prende a conversa: ela segue em sessão
    /// nova. Se a nova também o recebe, a antiga continua gravada.
    #[test]
    fn a_refused_history_does_not_trap_the_conversation() {
        brain::tests::use_fake_claude();
        let cfg = config("recusada");
        cfg.ensure_data_dir().unwrap();
        run(&cfg, vec![line("oi")]);
        let first = saved_session(&cfg).unwrap();
        let outs = run(&cfg, vec![line("HISTORICO_RECUSADO: e agora?")]);
        assert_eq!(last_error(&outs), Some(None), "{outs:#?}");
        let second = saved_session(&cfg).unwrap();
        assert_ne!(second, first);

        let outs = run(&cfg, vec![line("PEDIDO_RECUSADO: e isto?")]);
        assert!(last_error(&outs).flatten().is_some(), "{outs:#?}");
        assert_eq!(saved_session(&cfg), Some(second));
        let _ = std::fs::remove_dir_all(&cfg.data_dir);
    }

    /// A falha que o leme não conhece: uma vez, a mesma sessão responde na segunda; duas seguidas,
    /// a sessão nova responde e é a que fica.
    #[test]
    fn a_session_that_fails_twice_is_replaced() {
        brain::tests::use_fake_claude();
        let cfg = config("sessao-quebrada");
        cfg.ensure_data_dir().unwrap();
        run(&cfg, vec![line("oi")]);
        let first = saved_session(&cfg).unwrap();
        let prompts = brain::work_dir(&cfg).unwrap().join("prompts.txt");
        let sent = || std::fs::read_to_string(&prompts).unwrap().lines().count();

        std::fs::remove_file(&prompts).unwrap();
        let outs = run(&cfg, vec![line("SOLUCO: e agora?")]);
        assert_eq!(last_error(&outs), Some(None), "{outs:#?}");
        assert_eq!((sent(), saved_session(&cfg)), (2, Some(first.clone())));

        std::fs::remove_file(&prompts).unwrap();
        let outs = run(&cfg, vec![line("SESSAO_QUEBRADA: de novo")]);
        assert_eq!(last_error(&outs), Some(None), "{outs:#?}");
        assert_eq!(sent(), 3);
        assert_ne!(saved_session(&cfg), Some(first));
        let _ = std::fs::remove_dir_all(&cfg.data_dir);
    }

    /// O enchimento de um turno cortado, que o modelo imita, não é resposta nem aparece: a mensagem vai de novo
    /// na mesma sessão, e numa nova se ele insiste. Se ele já leu algo, quem a manda de novo é o operador.
    #[test]
    fn the_filler_of_a_cut_turn_is_not_an_answer() {
        brain::tests::use_fake_claude();
        let cfg = config("enchimento");
        cfg.ensure_data_dir().unwrap();
        run(&cfg, vec![line("oi")]);
        let first = saved_session(&cfg).unwrap();
        let prompts = brain::work_dir(&cfg).unwrap().join("prompts.txt");
        for (said, times, same) in [
            ("IMITA_UMA: e agora?", 2, true),
            ("IMITA_SEMPRE: e?", 3, false),
        ] {
            std::fs::remove_file(&prompts).unwrap();
            let outs = run(&cfg, vec![line(said)]);
            assert_eq!(last_error(&outs), Some(None), "{outs:#?}");
            assert!(
                !texts(&outs).is_empty() && !format!("{outs:?}").contains("No resp"),
                "{outs:#?}"
            );
            assert_eq!(
                std::fs::read_to_string(&prompts).unwrap().lines().count(),
                times
            );
            assert_eq!(saved_session(&cfg).as_ref() == Some(&first), same);
        }
        let outs = run(&cfg, vec![line("IMITA_SEMPRE DEPOIS_DE_LER: e?")]);
        assert_eq!(
            last_error(&outs),
            Some(Some("o Claude não respondeu".into())),
            "{outs:#?}"
        );
        assert!(!format!("{outs:?}").contains("No resp"), "{outs:#?}");
        let _ = std::fs::remove_dir_all(&cfg.data_dir);
    }

    /// Dois turnos automáticos antes da resposta: os dois aparecem.
    #[test]
    fn two_late_turns_both_show_up() {
        brain::tests::use_fake_claude();
        let cfg = config("dois-atrasados");
        cfg.ensure_data_dir().unwrap();
        // Num núcleo só: a resposta atrasada continua a pergunta anterior do mesmo processo.
        let outs = run_in_turns(&cfg, &["oi", "DOIS_ATRASADOS: e agora?"]);
        assert!(
            outs.iter().any(|o| matches!(o, Out::Text { text, .. }
                if text.contains("primeiro atrasado") && text.contains("segundo atrasado"))),
            "{outs:#?}"
        );
        let _ = std::fs::remove_dir_all(&cfg.data_dir);
    }

    /// A regra que o operador muda vai ao cérebro na mensagem seguinte, uma vez, sem outro processo; a
    /// tela recebe a lista, e uma troca inválida não grava nada e diz por quê.
    #[test]
    fn a_changed_rule_reaches_the_next_message_once() {
        brain::tests::use_fake_claude();
        let cfg = config("regra-conversa");
        cfg.ensure_data_dir().unwrap();
        let rule = |id: &str, text: &str| In::Rule {
            change: RuleChange {
                id: id.into(),
                text: Some(text.into()),
                ..Default::default()
            },
        };
        let outs = run_each(
            &cfg,
            vec![
                line("oi"),
                rule("pr", "Um trabalho pode abrir dois PRs."),
                rule("nenhuma", "x"),
                line("e agora?"),
                line("de novo"),
            ],
        );
        let sent =
            std::fs::read_to_string(brain::work_dir(&cfg).unwrap().join("prompts.txt")).unwrap();
        let sent: Vec<&str> = sent.lines().collect();
        let told = |s: &str| s.contains("as regras de trabalho que valem agora");
        assert_eq!(sent.len(), 3, "{sent:#?}");
        assert!(
            !told(sent[0]) && told(sent[1]) && !told(sent[2]),
            "{sent:#?}"
        );
        assert!(
            sent[1].contains("Um trabalho pode abrir dois PRs."),
            "{}",
            sent[1]
        );
        // O núcleo fechou, a regra mudou com ele fechado, e a conversa retoma: a lista que ela já
        // recebeu venceria a do prompt, então a de agora vai na primeira deste processo, e só nela.
        crate::rules::apply(
            &cfg,
            &RuleChange {
                id: "pr".into(),
                text: Some("Cada PR com o seu trabalho.".into()),
                ..Default::default()
            },
        )
        .unwrap();
        run_in_turns(&cfg, &["voltei", "mais uma"]);
        let again =
            std::fs::read_to_string(brain::work_dir(&cfg).unwrap().join("prompts.txt")).unwrap();
        let again: Vec<&str> = again.lines().skip(3).collect();
        assert!(
            told(again[0]) && again[0].contains("Cada PR com o seu trabalho.") && !told(again[1]),
            "{again:#?}"
        );
        let lists: Vec<&Vec<Rule>> = outs
            .iter()
            .filter_map(|o| match o {
                Out::Rules { rules } => Some(rules),
                _ => None,
            })
            .collect();
        assert!(lists.last().unwrap()[0].mine);
        assert!(
            outs.iter()
                .any(|o| matches!(o, Out::Note { text, .. } if text.contains("não há a regra"))),
            "{outs:#?}"
        );
        let _ = std::fs::remove_dir_all(&cfg.data_dir);
    }

    /// Uma falha passageira não troca a sessão: tenta de novo na mesma e, sem conseguir, diz o que
    /// houve em português.
    #[test]
    fn a_passing_failure_keeps_the_session() {
        brain::tests::use_fake_claude();
        let cfg = config("sobrecarga");
        cfg.ensure_data_dir().unwrap();
        run(&cfg, vec![line("oi")]);
        let first = saved_session(&cfg).unwrap();
        let prompts = brain::work_dir(&cfg).unwrap().join("prompts.txt");
        std::fs::remove_file(&prompts).unwrap();
        let outs = run(&cfg, vec![line("TROPECO: e agora?")]);
        assert_eq!(last_error(&outs), Some(None), "{outs:#?}");
        assert_eq!(
            std::fs::read_to_string(&prompts).unwrap().lines().count(),
            2
        );
        assert_eq!(saved_session(&cfg), Some(first.clone()));

        std::fs::remove_file(&prompts).unwrap();
        let outs = run(&cfg, vec![line("SOBRECARGA: de novo")]);
        let said = last_error(&outs).flatten().expect("o erro aparece");
        assert!(
            said.contains("sobrecarregado") && !said.contains("529"),
            "{said}"
        );
        assert_eq!(
            std::fs::read_to_string(&prompts).unwrap().lines().count(),
            2
        );
        assert_eq!(saved_session(&cfg), Some(first));
        let _ = std::fs::remove_dir_all(&cfg.data_dir);
    }

    /// Sem rede, a tela sabe uma vez, e sabe da volta: por uma mensagem que deu certo ou por uma olhada
    /// no GitHub que começou depois da falha. Até lá nenhuma mensagem se perde nem vira erro: a que falhou e
    /// as seguintes esperam na fila, na ordem, também com o leme fechado, e vão sozinhas.
    #[test]
    fn without_network_the_messages_wait_and_go_by_themselves() {
        brain::tests::use_fake_claude();
        let cfg = config("sem-rede");
        cfg.ensure_data_dir().unwrap();
        let answered = |outs: &[Out]| {
            let done = |o: &&Out| matches!(o, Out::Done { error: None, .. });
            outs.iter().filter(done).count()
        };
        let (itx, irx) = channel();
        let (otx, orx) = channel();
        let engine = {
            let cfg = cfg.clone();
            std::thread::spawn(move || core(&cfg, irx, otx, false).map_err(|e| e.to_string()))
        };
        let mut outs = Vec::new();
        let mut until = |what: &dyn Fn(&Out) -> bool| {
            while !outs.last().is_some_and(what) {
                outs.push(orx.recv_timeout(Duration::from_secs(60)).expect("a saída"));
            }
        };
        let held = |n: usize| move |o: &Out| matches!(o, Out::Queue { items } if items.len() == n);
        let down = brain::work_dir(&cfg).unwrap().join("fora-do-ar");
        std::fs::write(&down, "rede").unwrap();
        itx.send(line("CAI_A_REDE: a tabela duplicou?")).unwrap();
        until(&|o| matches!(o, Out::Offline { on: true }));
        itx.send(line("CAI_A_REDE: e o frete?")).unwrap();
        until(&held(2));
        itx.send(In::Quit).unwrap();
        engine.join().unwrap().unwrap();
        outs.extend(orx.try_iter());
        assert_eq!(on(&outs), [true]);
        let done = |o: &Out| matches!(o, Out::Done { .. });
        assert!(!outs.iter().any(done), "nada vira erro: {outs:#?}");

        // Aberto de novo ainda sem rede, com mais uma mensagem: as três esperam, e nada vira erro.
        let outs = run(&cfg, vec![line("CAI_A_REDE: e o prazo?")]);
        assert_eq!(on(&outs), [true]);
        assert!(!outs.iter().any(done), "{outs:#?}");

        // Aberto de novo, com a rede de volta: as três vão, na ordem, uma vez cada.
        std::fs::write(cfg.data_dir.join("cerebro/a-rede-voltou"), "").unwrap();
        std::fs::remove_file(&down).unwrap();
        let outs = run(&cfg, vec![]);
        assert_eq!(answered(&outs), 3, "{outs:#?}");
        let came: Vec<String> = (db::open(&cfg.db_path()).unwrap())
            .prepare("SELECT id FROM request ORDER BY n")
            .unwrap()
            .query_map([], |r| r.get(0))
            .unwrap()
            .map(Result::unwrap)
            .collect();
        // As de antes são as tentativas sem rede, que a tela guardou.
        assert!(answered_in_order(&outs).ends_with(&came), "{outs:#?}");

        let (tx, rx) = channel();
        let mut r = Chat::new(&cfg, db::open(&cfg.db_path()).unwrap(), tx);
        let looked = |r: &Chat, at: i64| {
            db::set_cursor(&r.c, watch::PRS, at as u64, 0).unwrap();
        };
        r.network(false);
        assert!(OFFLINE.load(Ordering::SeqCst), "o vigia sabe");
        let since = r.offline.unwrap();
        looked(&r, since - 1);
        r.waiting_panel().unwrap();
        assert_eq!(
            on(&unbusy(&rx)),
            [true],
            "a olhada de antes da falha não conta"
        );
        // A que deu certo só pede a conferência, uma vez por queda: o caminho até o Claude pode continuar
        // fechado, e uma mensagem mandada a cada olhada deixaria uma cópia por vez na conversa dele.
        let down = brain::work_dir(&cfg).unwrap().join("fora-do-ar");
        std::fs::write(&down, "rede").unwrap();
        let probed = |r: &mut Chat| {
            let asked = r.probe.is_some();
            while r.probe.is_some() {
                std::thread::sleep(Duration::from_millis(10));
                r.drain();
            }
            (asked, on(&unbusy(&rx)))
        };
        looked(&r, since + 1);
        r.waiting_panel().unwrap();
        assert_eq!(probed(&mut r), (true, vec![]));
        looked(&r, since + 2);
        r.waiting_panel().unwrap();
        assert_eq!(probed(&mut r), (false, vec![]));
        std::fs::remove_file(&down).unwrap();
        r.network(true);
        r.network(false);
        unbusy(&rx);
        looked(&r, r.offline.unwrap() + 1);
        r.waiting_panel().unwrap();
        assert_eq!(probed(&mut r), (true, vec![false]));
        assert!(!OFFLINE.load(Ordering::SeqCst));
        let _ = std::fs::remove_dir_all(&cfg.data_dir);

        // Uma noite sem rede não sobe um processo a cada 20 s.
        let min = |n: i64| n * 60_000;
        assert_eq!(probe_every(0, false), OFFLINE_EVERY);
        assert_eq!(probe_every(min(10), false), Duration::from_secs(60));
        assert_eq!(probe_every(min(600), false), Duration::from_secs(300));
        assert_eq!(probe_every(0, true), Duration::from_secs(300));
        // No `agy`, cada conferência deixa uma conversa guardada: a de tempo em tempo é a rara.
        let mut agy = config("sem-rede-agy");
        agy.backend = crate::config::Backend::Agy;
        agy.ensure_data_dir().unwrap();
        let mut a = Chat::new(&agy, db::open(&agy.db_path()).unwrap(), channel().0);
        a.network(false);
        a.tried = Instant::now().checked_sub(OFFLINE_EVERY * 2).unwrap();
        a.drain();
        assert!(a.probe.is_none());
        let _ = std::fs::remove_dir_all(&agy.data_dir);

        // O que o vigia faz: a passada inteira no tempo dela, e sem rede só a olhada, mais vezes.
        let ago = |s: u64| Some(Duration::from_secs(s));
        assert_eq!(due(None, None, false), (true, true));
        assert_eq!(due(ago(60), ago(60), false), (false, false));
        assert_eq!(due(ago(60), ago(60), true), (true, false));
        assert_eq!(due(ago(60), ago(5), true), (false, false));
        assert_eq!(due(ago(300), ago(5), true), (true, true));
    }

    /// O que a janela diz da rede é só uma dica: quem liga e desliga a faixa é a conferência.
    #[test]
    fn the_window_only_hints_at_the_network() {
        brain::tests::use_fake_claude();
        let cfg = config("dica-da-rede");
        cfg.ensure_data_dir().unwrap();
        let down = brain::work_dir(&cfg).unwrap().join("fora-do-ar");
        let (tx, rx) = channel();
        let mut r = Chat::new(&cfg, db::open(&cfg.db_path()).unwrap(), tx);
        let mut hint = |on_line: bool| {
            r.input(In::Online { on: on_line }).unwrap();
            assert!(unbusy(&rx).is_empty(), "antes da conferência, nada muda");
            let asked = r.probe.is_some();
            while r.probe.is_some() {
                std::thread::sleep(Duration::from_millis(10));
                r.mind();
            }
            (asked, on(&unbusy(&rx)))
        };
        assert_eq!(
            hint(false),
            (true, vec![]),
            "há rede, e a janela se enganou"
        );
        assert_eq!(hint(true), (false, vec![]), "nada a conferir");
        std::fs::write(&down, "recusada").unwrap();
        let t = Instant::now();
        assert_eq!(hint(false), (true, vec![true]));
        // Antes do prazo de quem tem pressa: quem respondeu foi a segunda recusa, e não ele.
        assert!(t.elapsed() < worker::ANSWER, "{:?}", t.elapsed());
        assert_eq!(hint(true), (true, vec![]), "a janela voltou, a rede não");
        std::fs::remove_file(&down).unwrap();
        assert_eq!(hint(true), (true, vec![false]));
        // Engolida, a conexão não dá aviso nenhum: quem decide é o prazo.
        std::fs::write(&down, "mudo").unwrap();
        let t = Instant::now();
        assert_eq!(hint(false), (true, vec![true]));
        // O prazo curto, e não o de quem tem calma.
        assert!(t.elapsed() < OFFLINE_EVERY, "{:?}", t.elapsed());
        let _ = std::fs::remove_dir_all(&cfg.data_dir);
    }

    /// A rede cai no meio de uma resposta, e o Claude Code emudece sem avisar: a faixa vem em segundos. Quem só
    /// leu e escreveu vai de novo sozinho, e o pedaço dá lugar à resposta nova; quem já pediu uma ação fica como
    /// está, com o «Tentar de novo», que manda conferir antes de refazer.
    #[test]
    fn a_turn_that_goes_silent_without_network_stops_in_seconds() {
        brain::tests::use_fake_claude();
        for acts in [false, true] {
            let cfg = config(&format!("emudece-{acts}"));
            cfg.ensure_data_dir().unwrap();
            let work = brain::work_dir(&cfg).unwrap();
            let sent = || std::fs::read_to_string(work.join("prompts.txt")).unwrap();
            let ((itx, irx), (otx, orx)) = (channel(), channel());
            let engine = {
                let cfg = cfg.clone();
                std::thread::spawn(move || core(&cfg, irx, otx, false).map_err(|e| e.to_string()))
            };
            let mut outs = Vec::new();
            let mut until = |want: &dyn Fn(&Out) -> bool| -> Vec<Out> {
                let mut new = Vec::new();
                while !new.last().is_some_and(want) {
                    new.push(orx.recv_timeout(Duration::from_secs(40)).expect("a saída"));
                }
                outs.extend(new.iter().cloned());
                new
            };
            let back = || {
                std::fs::write(work.join("a-rede-voltou"), "").unwrap();
                std::fs::remove_file(work.join("fora-do-ar")).unwrap();
                itx.send(In::Online { on: true }).unwrap();
            };
            std::fs::write(work.join("fora-do-ar"), "recusada").unwrap();
            let said = if acts { "EMUDECE AGINDO" } else { "EMUDECE" };
            itx.send(line(&format!("{said}: duplicou?"))).unwrap();
            until(&|o| matches!(o, Out::Partial { text, .. } if text == "A tabela du"));
            let t = Instant::now();
            // Numa conversa limpa, o turno trouxe texto de outras pessoas (a volta de uma análise).
            let mut session = String::new();
            actions::edit_turn(&actions::turn_file(&cfg, fronts::GERAL), |t| {
                t["contaminado"] = true.into();
                session = t["sessao"].as_str().unwrap().into();
                // E já tinha dito o destino do pedido, antes de escrever a resposta.
                let c = db::open(&cfg.db_path()).unwrap();
                t["destinos"] = json!([requests::before(&c, 1).unwrap()]);
                assert!(requests::close(&c, 1, "respondido", "").unwrap());
            })
            .unwrap();
            let run = cfg.data_dir.join("run");
            actions::keep(&run, &session, actions::Kept::Clean).unwrap();
            until(&|o| matches!(o, Out::Offline { on: true }));
            // Antes dos 20 s em que o turno mudo pararia de qualquer jeito (`mind`).
            assert!(t.elapsed() < OFFLINE_EVERY, "{:?}", t.elapsed());
            let answered = |o: &Out| matches!(o, Out::Done { .. });
            if acts {
                let end = until(&answered);
                assert_eq!(last_error(&end), Some(Some(HALF_DONE.into())));
                assert_eq!(texts(&end), ["A tabela du"], "o que ele escreveu fica");
                let fate = until(&|o| matches!(o, Out::Fate { fate, .. } if fate == "falhou"));
                let Some(Out::Fate { id, note, .. }) = fate.last() else {
                    unreachable!()
                };
                assert_eq!(note, CUT_OFF);
                back();
                until(&|o| matches!(o, Out::Offline { on: false }));
                assert_eq!(sent().lines().count(), 1, "sozinha, ela não vai");
                // Com outro turno rodando, ela vai ao lado: só o turno dela manda conferir o que já foi feito. O
                // segundo clique não manda outra.
                itx.send(line("NO_MEIO: e o frete?")).unwrap();
                until(&|o| matches!(o, Out::Steps { .. }));
                for _ in 0..2 {
                    itx.send(In::Again { id: id.clone() }).unwrap();
                }
                until(&answered);
                itx.send(line("JUNTO e a nota?")).unwrap();
                until(&answered);
                let heard = std::fs::read_to_string(work.join("no-meio.txt")).unwrap();
                assert!(
                    heard.contains("e a nota?") && !heard.contains("EMUDECE"),
                    "{heard}"
                );
                let sent = sent();
                assert_eq!(sent.lines().count(), 4);
                let again = sent
                    .lines()
                    .filter(|l| l.contains("este pedido parou no meio"));
                assert_eq!(again.count(), 1, "{sent}");
            } else {
                until(&|o| matches!(o, Out::Queue { items } if items.len() == 1));
                let mark = actions::kept(&run, &session);
                assert_eq!(mark, actions::Kept::Others, "o texto continua na conversa");
                back();
                let new = until(&answered);
                assert_eq!(last_error(&new), Some(None), "{new:#?}");
                let again = |o: &Out| matches!(o, Out::Answers { again: true, .. });
                assert!(new.iter().any(again), "a tela troca o pedaço: {new:#?}");
                assert_eq!(sent().lines().count(), 2);
                assert!(!sent().contains("parou no meio"), "nada a conferir");
            }
            itx.send(In::Quit).unwrap();
            engine.join().unwrap().unwrap();
            assert_eq!(
                outs.iter().filter(|o| answered(o)).count(),
                if acts { 3 } else { 1 }
            );
            let kept = if acts { 3 } else { 1 };
            assert_eq!(requests_of(&cfg).len(), kept, "é sempre a mesma mensagem");
            let _ = std::fs::remove_dir_all(&cfg.data_dir);
        }
    }

    /// «Tentar de novo» numa mensagem de outra frente não leva o operador para ela.
    #[test]
    fn trying_again_keeps_the_front_the_operator_is_in() {
        brain::tests::use_fake_claude();
        let cfg = config("de-novo-frente");
        cfg.ensure_data_dir().unwrap();
        let (tx, _rx) = channel();
        let mut r = Chat::new(&cfg, db::open(&cfg.db_path()).unwrap(), tx);
        let n = requests::add(&r.c, "a", fronts::GERAL, "guarda o motivo", &[], false).unwrap();
        requests::close(&r.c, n, "falhou", CUT_OFF).unwrap();
        r.current = Some(("fretes".into(), time::now_ms()));
        r.again("a").unwrap();
        assert!(r.running.contains_key(fronts::GERAL));
        r.settle().unwrap();
        assert_eq!(r.current.as_ref().unwrap().0, "fretes");
        let _ = std::fs::remove_dir_all(&cfg.data_dir);
    }

    /// O cérebro que não sobe acaba o turno na tela, que já mostrava que ele pensa.
    #[test]
    fn a_brain_that_does_not_start_ends_the_turn_on_the_screen() {
        brain::tests::use_fake_claude();
        let cfg = config("nao-sobe");
        cfg.ensure_data_dir().unwrap();
        std::fs::write(cfg.data_dir.join("cerebro"), "").unwrap();
        let outs = run(&cfg, vec![line("oi")]);
        let at = |f: &dyn Fn(&Out) -> bool| outs.iter().position(f);
        let (began, ended) = (
            at(&|o| matches!(o, Out::Answers { .. })),
            at(&|o| matches!(o, Out::Done { error: Some(_), .. })),
        );
        assert!(began.is_some() && began < ended, "{outs:#?}");
        let c = db::open(&cfg.db_path()).unwrap();
        assert_eq!(requests::waiting(&c).unwrap().len(), 1);
        let _ = std::fs::remove_dir_all(&cfg.data_dir);
    }

    /// Um turno mudo pede a conferência uma vez por silêncio. Com rede, o que emudeceu no meio da resposta perdeu
    /// só a conexão, e para uma vez; o que ainda não respondeu pode estar demorando. Sem rede, todos param.
    #[test]
    fn a_silent_turn_asks_for_the_check_and_stops_only_when_it_must() {
        brain::tests::use_fake_claude();
        let cfg = config("mudo");
        cfg.ensure_data_dir().unwrap();
        let (tx, rx) = channel();
        let mut r = Chat::new(&cfg, db::open(&cfg.db_path()).unwrap(), tx);
        let ago = |s: u64| Instant::now().checked_sub(Duration::from_secs(s));
        let inbox = Arc::<Mutex<brain::Inbox>>::default();
        let turn = |again: bool| Running {
            stop: Arc::default(),
            ws: "geral".into(),
            n: 1,
            id: None,
            now: 0,
            before: 0,
            root: None,
            rules: String::new(),
            inbox: inbox.clone(),
            again,
            sorting: false,
            asked: None,
        };
        let mind = |r: &mut Chat, silent: Option<Instant>, midway: bool| {
            (*inbox.lock().unwrap()) = brain::Inbox {
                silent,
                midway,
                ..Default::default()
            };
            r.mind();
            let asked = r.probe.is_some();
            while r.probe.is_some() {
                std::thread::sleep(Duration::from_millis(10));
                r.probed();
            }
            (asked, inbox.lock().unwrap().cut)
        };
        r.running.insert("geral".into(), turn(false));
        assert_eq!(
            mind(&mut r, None, true),
            (false, false),
            "com uma ferramenta"
        );
        assert_eq!(mind(&mut r, ago(1), true), (false, false));
        let since = ago(4);
        assert_eq!(mind(&mut r, since, true), (true, false));
        assert_eq!(
            mind(&mut r, since, true),
            (false, false),
            "o mesmo silêncio"
        );
        assert_eq!(mind(&mut r, ago(4), true), (true, false), "outro");
        assert_eq!(
            mind(&mut r, ago(21), true),
            (false, true),
            "a conexão morreu"
        );
        assert_eq!(mind(&mut r, ago(21), false), (true, false), "só demora");
        r.running.insert("geral".into(), turn(true));
        assert_eq!(mind(&mut r, ago(21), true), (true, false), "uma vez só");
        assert!(on(&unbusy(&rx)).is_empty(), "há rede");
        r.network(false);
        assert_eq!(mind(&mut r, ago(4), false), (false, true));
        assert_eq!(mind(&mut r, ago(1), false), (false, false));
        r.network(true);
        // A conferência disse que não há, mas o turno que a pediu voltou a ouvir o Claude: ela se enganou.
        std::fs::write(
            brain::work_dir(&cfg).unwrap().join("fora-do-ar"),
            "recusada",
        )
        .unwrap();
        unbusy(&rx);
        inbox.lock().unwrap().silent = ago(4);
        r.mind();
        inbox.lock().unwrap().silent = Some(Instant::now());
        while r.probe.is_some() {
            std::thread::sleep(Duration::from_millis(10));
            r.probed();
        }
        assert!(on(&unbusy(&rx)).is_empty());
        let _ = std::fs::remove_dir_all(&cfg.data_dir);
    }

    /// Com a rede caída antes da mensagem, os conectores nem aparecem: a faixa não espera o minuto deles, e a
    /// mensagem não chega a ir.
    #[test]
    fn without_network_the_connectors_are_not_waited_for() {
        brain::tests::use_fake_claude();
        let cfg = thread_config("sem-conectores");
        let work = brain::work_dir(&cfg).unwrap();
        std::fs::write(work.join("sem-conectores"), "").unwrap();
        std::fs::write(work.join("fora-do-ar"), "recusada").unwrap();
        let (tx, rx) = channel();
        let mut r = Chat::new(&cfg, db::open(&cfg.db_path()).unwrap(), tx);
        r.input(line("oi")).unwrap();
        let t = Instant::now();
        while r.queue.is_empty() {
            assert!(t.elapsed() < Duration::from_secs(8), "{:?}", t.elapsed());
            std::thread::sleep(Duration::from_millis(10));
            r.mind();
            if let Ok(e) = r.ended.1.try_recv() {
                r.finish(e).unwrap();
            }
        }
        let outs = unbusy(&rx);
        assert_eq!(on(&outs), [true]);
        assert!(!outs.iter().any(|o| matches!(o, Out::Done { .. })));
        assert!(!work.join("prompts.txt").exists(), "a mensagem não foi");
        let _ = std::fs::remove_dir_all(&cfg.data_dir);
    }

    /// Abrir o Claude Code leva segundos na primeira vez, e o motor não espera: cada mensagem aparece na hora.
    #[test]
    fn a_slow_start_does_not_hold_the_other_messages() {
        brain::tests::use_fake_claude();
        let mut cfg = config("sobe-devagar");
        cfg.claude_dir = cfg.data_dir.join("conta");
        cfg.ensure_data_dir().unwrap();
        std::fs::create_dir_all(&cfg.claude_dir).unwrap();
        std::fs::write(cfg.claude_dir.join("sobe-devagar"), "").unwrap();
        let (tx, rx) = channel();
        let mut r = Chat::new(&cfg, db::open(&cfg.db_path()).unwrap(), tx);
        let t = Instant::now();
        for text in ["uma", "duas", "três"] {
            r.input(line(text)).unwrap();
        }
        assert!(t.elapsed() < Duration::from_secs(1), "{:?}", t.elapsed());
        let mine = |o: &Out| matches!(o, Out::Mine { .. });
        assert_eq!(unbusy(&rx).iter().filter(|o| mine(o)).count(), 3);
        r.settle().unwrap();
        let _ = std::fs::remove_dir_all(&cfg.data_dir);
    }

    /// Só duas falhas que não passam trocam a sessão: uma passageira e outra desconhecida, não.
    #[test]
    fn a_passing_failure_does_not_count_towards_a_new_session() {
        brain::tests::use_fake_claude();
        let cfg = config("tropeco-e-outra");
        cfg.ensure_data_dir().unwrap();
        run(&cfg, vec![line("oi")]);
        let first = saved_session(&cfg).unwrap();
        let prompts = brain::work_dir(&cfg).unwrap().join("prompts.txt");
        std::fs::remove_file(&prompts).unwrap();
        run(&cfg, vec![line("TROPECO SESSAO_QUEBRADA: e agora?")]);
        let sent = std::fs::read_to_string(&prompts).unwrap();
        assert_eq!(sent.lines().count(), 2, "{sent}");
        assert_eq!(saved_session(&cfg), Some(first));
        let _ = std::fs::remove_dir_all(&cfg.data_dir);
    }

    /// A resposta atrasada que chegou numa tentativa que falhou aparece mesmo assim, com a pergunta
    /// dela: na repetição na mesma sessão, no processo novo e na sessão nova.
    #[test]
    fn a_late_reply_survives_every_retry() {
        brain::tests::use_fake_claude();
        for (name, said) in [
            ("atrasada-mesma", "ATRASADO_E_CAI TROPECO"),
            ("atrasada-processo", "ATRASADO_E_CAI MORRE_UMA_VEZ"),
            ("atrasada-sessao", "ATRASADO_E_CAI DUAS_SEGUIDAS"),
        ] {
            let cfg = config(name);
            cfg.ensure_data_dir().unwrap();
            let outs = run_in_turns(&cfg, &["oi", said]);
            assert!(
                outs.iter().any(|o| matches!(o, Out::Text { text, .. }
                    if text == "resposta atrasada\n\nresposta atrasada")),
                "{name}: {outs:#?}"
            );
            assert!(
                outs.iter().any(|o| matches!(o, Out::Note { text, .. }
                    if text.contains("sobre «oi»"))),
                "{name}: {outs:#?}"
            );
            assert_eq!(last_error(&outs), Some(None), "{name}: {outs:#?}");
            let _ = std::fs::remove_dir_all(&cfg.data_dir);
        }
    }
}
