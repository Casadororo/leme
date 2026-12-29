//! `leme chat`: a conversa no terminal, em ratatui, feita para caber num celular por ssh, mosh ou
//! tmux. O núcleo (`chat.rs`) roda numa thread e manda o que mostrar pelo canal; aqui ficam a tela e
//! as teclas, que seguem o prompt do Claude Code e o que o deck já resolveu:
//!
//! - edição como no Claude Code (`field.rs`, do deck); Shift+Enter (onde o terminal tem o protocolo
//!   de teclado do kitty), Alt+Enter ou `\` + Enter quebram a linha; o que se cola não envia;
//! - ↑ ↓ no histórico, Ctrl+R busca nele; PageUp e PageDown rolam a conversa;
//! - Ctrl+C (ou Esc com a linha vazia) interrompe o turno; parado, Ctrl+C pede confirmação para
//!   sair, e Ctrl+D sai com a linha vazia; Esc cancela.

use crate::chat::{self, In, Level, Out};
use crate::config::Config;
use crate::field::Field;
use crate::{Res, markdown, redact};
use ratatui::Frame;
use ratatui::crossterm::event::{
    self, DisableBracketedPaste, EnableBracketedPaste, Event, KeyCode, KeyEvent, KeyEventKind,
    KeyModifiers, KeyboardEnhancementFlags, PopKeyboardEnhancementFlags,
    PushKeyboardEnhancementFlags,
};
use ratatui::crossterm::{execute, terminal::supports_keyboard_enhancement};
use ratatui::layout::{Position, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::io::Write;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::Duration;
use unicode_width::UnicodeWidthStr;

/// Quantas linhas da mensagem sendo escrita aparecem de uma vez.
const INPUT_ROWS: usize = 6;
const HISTORY_MAX: usize = 500;
const HISTORY_FILE: &str = "historico-chat.jsonl";

/// O tipo de uma linha da conversa, para escolher o estilo.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Kind {
    Text,
    /// A resposta do cérebro, em markdown (`markdown.rs`).
    Md,
    /// Rota, passos, avisos do núcleo.
    Dim,
    Warn,
    /// O cartão de uma proposta.
    Card,
    /// A mensagem do operador, como ele a mandou.
    Mine,
}

/// O que uma tecla pede para fora da tela.
#[derive(Debug, PartialEq)]
pub enum Act {
    Nothing,
    /// Uma linha para o núcleo; vazia, decide o cartão que estiver esperando.
    Send(String),
    Interrupt,
    Quit,
}

pub struct App {
    pub field: Field,
    pub lines: Vec<(Kind, String)>,
    /// Os passos de ferramenta de cada turno em andamento, por frente.
    pub live: BTreeMap<String, String>,
    /// O texto que o cérebro de cada frente está escrevendo, até o bloco chegar inteiro (`Out::Text`).
    pub partial: BTreeMap<String, String>,
    /// A frente do último turno mostrado: quando a resposta de outra frente chega no meio, ela vem
    /// com o nome da frente antes.
    turn_ws: String,
    /// As ações que rodam e se a linha de «executando» deixou cancelar (`Out::Running`): o aviso de
    /// «não dá mais para cancelar» só vem de uma que deixava.
    running: HashMap<i64, bool>,
    /// O que a tela já mostrou da conversa do trabalho aberto: o número de cada mensagem e se ela não
    /// chegou.
    talked: (String, HashSet<(u32, bool)>),
    pub front: String,
    /// As frentes ligadas à atual (`links.toml`).
    pub links: Vec<String>,
    pub busy: bool,
    /// `None` segue o fim da conversa; `Some(n)`, rolada, a primeira linha de tela mostrada.
    pub top: Option<usize>,
    pub history: Vec<String>,
    browsing: Option<usize>,
    draft: String,
    /// Ctrl+R: o que se busca e quantas ocorrências mais novas pular.
    pub search: Option<(String, usize)>,
    pub confirm_quit: bool,
    /// Largura e altura da área da conversa no último desenho.
    pub view: (u16, u16),
}

impl App {
    pub fn new(history: Vec<String>) -> App {
        App {
            field: Field::default(),
            lines: Vec::new(),
            live: BTreeMap::new(),
            partial: BTreeMap::new(),
            turn_ws: String::new(),
            running: HashMap::new(),
            talked: Default::default(),
            front: "geral".into(),
            links: Vec::new(),
            busy: false,
            top: None,
            history,
            browsing: None,
            draft: String::new(),
            search: None,
            confirm_quit: false,
            view: (80, 20),
        }
    }

    pub fn key(&mut self, k: KeyEvent) -> Act {
        let ctrl = k.modifiers.contains(KeyModifiers::CONTROL);
        let alt = k.modifiers.contains(KeyModifiers::ALT);
        let shift = k.modifiers.contains(KeyModifiers::SHIFT);
        if self.search.is_some() {
            self.search_key(k, ctrl);
            return Act::Nothing;
        }
        let quitting = std::mem::take(&mut self.confirm_quit);
        match k.code {
            KeyCode::Char('c') if ctrl => {
                if self.busy {
                    return Act::Interrupt;
                }
                if quitting {
                    return Act::Quit;
                }
                self.confirm_quit = true;
            }
            KeyCode::Char('d') if ctrl && self.field.text.is_empty() => return Act::Quit,
            KeyCode::Esc if quitting => {}
            KeyCode::Esc if self.busy && self.field.text.is_empty() => return Act::Interrupt,
            KeyCode::Esc => {
                self.field = Field::default();
                self.browsing = None;
            }
            KeyCode::Char('r') if ctrl && !self.history.is_empty() => {
                self.search = Some((String::new(), 0));
            }
            KeyCode::Enter if shift || alt => self.field.insert('\n'),
            KeyCode::Enter if self.field.text[..self.field.cursor].ends_with('\\') => {
                // `\` + Enter quebra a linha, como no Claude Code: o `\` vira a quebra.
                let at = self.field.cursor - 1;
                self.field.text.replace_range(at..at + 1, "\n");
            }
            KeyCode::Enter => return self.submit(),
            KeyCode::Up if !self.field.text[..self.field.cursor].contains('\n') => {
                self.history_step(true)
            }
            KeyCode::Down if !self.field.text[self.field.cursor..].contains('\n') => {
                self.history_step(false)
            }
            KeyCode::PageUp => self.scroll(true),
            KeyCode::PageDown => self.scroll(false),
            _ => {
                self.field.key(k, true);
            }
        }
        Act::Nothing
    }

    /// O que se cola entra inteiro, com as quebras, e não envia.
    pub fn paste(&mut self, text: &str) {
        let text = text
            .replace("\r\n", "\n")
            .replace('\r', "\n")
            .replace('\t', "  ");
        for c in text.chars().filter(|c| !c.is_control() || *c == '\n') {
            self.field.insert(c);
        }
    }

    /// O que o núcleo manda vira linhas; a linha dos passos de uma frente some com o texto dela.
    pub fn out(&mut self, o: Out) {
        let lines: Vec<(Kind, String)> = match o {
            // Os passos entram embaixo do texto, que já chegou inteiro antes deles.
            Out::Steps { ws, line, .. } => {
                // Um bloco só de quebras de linha não vira texto: sem isto, ele tapava os passos.
                if self.partial.get(&ws).is_some_and(|p| p.trim().is_empty()) {
                    self.partial.remove(&ws);
                }
                self.live.insert(ws, line);
                return;
            }
            Out::Front { ws, links, task } => {
                let switched = self.front != ws;
                self.front = ws;
                self.links = links.into_iter().map(|l| l.ws).collect();
                // Ao abrir a conversa de uma tarefa, o cartão dela: a pergunta e o resultado.
                match task {
                    Some(t) if switched => {
                        let mut v = vec![(
                            Kind::Dim,
                            format!(
                                "── conversa da tarefa «{}» · {} · /frente volta a {}",
                                t.title, t.state, t.back
                            ),
                        )];
                        if !t.question.is_empty() {
                            v.push((Kind::Dim, format!("pergunta: {}", t.question)));
                        }
                        // A do trabalho é uma conversa, e chega logo atrás (`Out::Talk`).
                        if t.kind != "trabalho" {
                            v.extend(t.text.lines().map(|l| (Kind::Text, l.to_string())));
                        }
                        self.talked = Default::default();
                        v
                    }
                    _ => return,
                }
            }
            Out::Talk { id, items } => {
                if self.talked.0 != id {
                    self.talked = (id, HashSet::new());
                }
                let mut v = vec![];
                for m in items {
                    let new = self.talked.1.insert((m.n, m.error.is_some()));
                    match (&m.error, &m.from) {
                        _ if !new => {}
                        (Some(e), _) => {
                            v.push((Kind::Warn, format!("«{}» não chegou: {e}", m.text)));
                        }
                        (None, Some(_)) => {
                            v.push((Kind::Md, m.text));
                        }
                        (None, None) => v.push((Kind::Mine, m.text)),
                    }
                }
                v
            }
            Out::Busy { busy } => {
                self.busy = busy;
                if !busy {
                    self.live.clear();
                    self.partial.clear();
                }
                return;
            }
            Out::Partial { ws, text } => {
                self.live.remove(&ws);
                self.partial.entry(ws).or_default().push_str(&text);
                return;
            }
            // O painel é do app; na TUI, o `/tarefas`, e a pergunta de um trabalho chega como evento.
            // A TUI já diz a fila numa nota quando a mensagem entra nela.
            Out::Quit
            | Out::Task { .. }
            | Out::TaskGone { .. }
            | Out::Queue { .. }
            | Out::Got { .. }
            | Out::Side { .. }
            | Out::Fate { .. }
            | Out::Answers { .. }
            | Out::Asking { .. }
            | Out::Settings { .. }
            | Out::Memory { .. }
            | Out::Agenda { .. }
            | Out::Sessions { .. }
            | Out::Waiting { .. }
            | Out::Prs { .. }
            | Out::Offline { .. }
            | Out::Welcome { .. }
            | Out::Rules { .. }
            | Out::Image { .. }
            | Out::Transcript { .. }
            | Out::VoiceStatus { .. } => return,
            Out::Clear => {
                self.lines.clear();
                self.partial.clear();
                self.live.clear();
                self.top = None;
                return;
            }
            Out::Mine { text, images, .. } => {
                self.top = None;
                // A TUI não desenha imagem: diz quantas foram.
                let pics = match images.len() {
                    0 => String::new(),
                    1 => " [1 imagem]".into(),
                    n => format!(" [{n} imagens]"),
                };
                vec![(Kind::Mine, format!("{text}{pics}").trim().to_string())]
            }
            Out::Route { ws, line, back, .. } => {
                self.turn_ws = ws;
                // A troca que o operador não pediu aparece com o caminho de volta.
                let line = match back {
                    Some(b) => format!("{line} · saiu de {b}: /mover {b} volta"),
                    None => line,
                };
                // A conversa de sempre vem sem linha.
                match line.is_empty() {
                    true => Vec::new(),
                    false => vec![(Kind::Dim, line)],
                }
            }
            // O «ver» do app, aqui à vista: uma linha recuada por item, já com teto.
            Out::Event {
                line,
                open,
                link,
                detail,
                ..
            } => {
                let open = open.or(link.map(|l| l.url));
                let line = match open {
                    Some(open) => format!("{line} · {open}"),
                    None => line,
                };
                std::iter::once(line)
                    .chain(detail.into_iter().map(|d| format!("  {d}")))
                    .map(|l| (Kind::Dim, l))
                    .collect()
            }
            Out::Text { ws, text, brief } => {
                self.partial.remove(&ws);
                self.live.remove(&ws);
                let mut v = self.switch(ws);
                v.push((if brief { Kind::Dim } else { Kind::Md }, text));
                v
            }
            Out::Done {
                ws,
                line,
                interrupted,
                error,
                ..
            } => {
                self.partial.remove(&ws);
                self.live.remove(&ws);
                let mut v = self.switch(ws);
                v.push((Kind::Dim, line));
                if interrupted {
                    v.push((Kind::Dim, "(interrompido)".into()));
                }
                v.extend(error.map(|e| (Kind::Warn, format!("erro: {e}"))));
                v
            }
            Out::Remembered { text, .. } => {
                vec![(Kind::Dim, format!("guardei na memória: {text}"))]
            }
            Out::Proposal { id, lines, .. } => {
                self.running.remove(&id);
                lines.into_iter().map(|l| (Kind::Card, l)).collect()
            }
            // O comando só se oferece quando funciona: o merge e o trabalho não cancelam, e uma
            // escrita que já passou do portão também não.
            Out::Running { id, cancel } => match self.running.insert(id, cancel) {
                None if cancel => {
                    vec![(Kind::Dim, "executando… (/cancelar-acao para parar)".into())]
                }
                None => vec![(Kind::Dim, "executando…".into())],
                Some(true) if !cancel => vec![(
                    Kind::Dim,
                    "a escrita já passou do portão: não dá mais para cancelar".into(),
                )],
                Some(_) => vec![],
            },
            Out::Decided {
                id,
                status,
                line,
                link,
                ..
            } => {
                self.running.remove(&id);
                let kind = match status.as_str() {
                    "feita" => Kind::Text,
                    "falhou" | "incerta" => Kind::Warn,
                    _ => Kind::Dim,
                };
                // A primeira linha é a frase; o texto da própria ferramenta vem depois, apagado.
                let mut parts = line.split('\n');
                let mut v = vec![(kind, parts.next().unwrap_or_default().to_string())];
                v.extend(parts.map(|l| (Kind::Dim, format!("  {l}"))));
                v.extend(link.map(|l| (Kind::Dim, format!("  {} · {}", l.label, l.url))));
                v
            }
            Out::Checked { line, ok, .. } => {
                vec![(if ok { Kind::Dim } else { Kind::Warn }, line)]
            }
            Out::Note { level, text, .. } => {
                let kind = match level {
                    Level::Text => Kind::Text,
                    Level::Dim | Level::Rule => Kind::Dim,
                    Level::Warn => Kind::Warn,
                };
                vec![(kind, text)]
            }
        };
        self.lines.extend(lines);
    }

    /// A resposta de uma frente chegando depois de a conversa mostrar outra: o nome dela antes.
    fn switch(&mut self, ws: String) -> Vec<(Kind, String)> {
        let ws = chat::front_of(&ws).to_string();
        if ws.is_empty() || ws == self.turn_ws {
            return vec![];
        }
        let line = format!("→ {ws}");
        self.turn_ws = ws;
        vec![(Kind::Dim, line)]
    }

    fn submit(&mut self) -> Act {
        let text = std::mem::take(&mut self.field).text;
        self.browsing = None;
        if text.is_empty() {
            // Enter na linha vazia decide o cartão que estiver esperando, com ou sem turno rodando.
            return Act::Send(text);
        }
        if text.trim().is_empty() {
            return Act::Nothing;
        }
        if self.history.last() != Some(&text) {
            self.history.push(text.clone());
        }
        self.top = None;
        // A mensagem volta do núcleo (`Out::Mine`); só o que fica na tela se mostra daqui.
        match text.trim() {
            "/parar" if self.busy => Act::Interrupt,
            // Sem turno rodando, o núcleo ainda para as pesquisas em segundo plano.
            "/sair" => Act::Quit,
            _ => Act::Send(text),
        }
    }

    fn history_step(&mut self, up: bool) {
        if self.history.is_empty() {
            return;
        }
        let at = match (self.browsing, up) {
            (None, true) => {
                self.draft = self.field.text.clone();
                self.history.len() - 1
            }
            (None, false) => return,
            (Some(i), true) => i.saturating_sub(1),
            (Some(i), false) if i + 1 < self.history.len() => i + 1,
            (Some(_), false) => {
                self.browsing = None;
                self.field = Field::new(&std::mem::take(&mut self.draft));
                return;
            }
        };
        self.browsing = Some(at);
        self.field = Field::new(&self.history[at]);
    }

    /// A ocorrência da busca: a mais nova que contém o que se busca, pulando `skip`.
    pub fn found(&self) -> Option<&String> {
        let (query, skip) = self.search.as_ref()?;
        self.history
            .iter()
            .rev()
            .filter(|h| h.contains(query.as_str()))
            .nth(*skip)
    }

    fn search_key(&mut self, k: KeyEvent, ctrl: bool) {
        let Some((query, skip)) = self.search.as_mut() else {
            return;
        };
        match k.code {
            KeyCode::Char('r') if ctrl => {
                *skip += 1;
                if self.found().is_none() {
                    self.search.as_mut().expect("em busca").1 -= 1;
                }
            }
            KeyCode::Esc => self.search = None,
            KeyCode::Char('c' | 'g') if ctrl => self.search = None,
            KeyCode::Enter | KeyCode::Tab => {
                if let Some(text) = self.found().cloned() {
                    self.field = Field::new(&text);
                }
                self.search = None;
            }
            KeyCode::Backspace => {
                query.pop();
                *skip = 0;
            }
            KeyCode::Char(c) if !ctrl => {
                query.push(c);
                *skip = 0;
            }
            _ => {}
        }
    }

    fn scroll(&mut self, up: bool) {
        let (width, height) = (self.view.0 as usize, self.view.1 as usize);
        let max_top = self.rows(width).len().saturating_sub(height);
        let page = height.saturating_sub(2).max(1);
        let top = self.top.unwrap_or(max_top);
        let next = if up {
            top.saturating_sub(page)
        } else {
            top + page
        };
        self.top = (next < max_top).then_some(next);
    }

    /// A conversa em linhas de tela de `width` colunas.
    pub fn rows(&self, width: usize) -> Vec<Line<'static>> {
        let mut rows = Vec::new();
        for (n, (kind, text)) in self.lines.iter().enumerate() {
            if *kind == Kind::Mine && n > 0 {
                rows.push(Line::raw(""));
            }
            if *kind == Kind::Md {
                rows.extend(markdown::rows(text, width));
                continue;
            }
            let style = look(*kind, text);
            let (first, rest) = if *kind == Kind::Mine {
                ("› ", "  ")
            } else {
                ("", "")
            };
            for (i, line) in text.split('\n').enumerate() {
                let lead = if i == 0 { first } else { rest };
                // O recuo da linha (o «  │ » do texto do cartão) se repete na continuação.
                let mut hang = line.len() - line.trim_start_matches([' ', '│']).len();
                if line[..hang].width() * 2 > width {
                    hang = 0;
                }
                let (indent, body) = line.split_at(hang);
                let room = width.saturating_sub(lead.width() + indent.width());
                for (j, (from, to)) in wrap(body, room).into_iter().enumerate() {
                    let lead = if j == 0 { lead } else { rest };
                    rows.push(Line::from(vec![
                        Span::styled(format!("{lead}{indent}"), style),
                        Span::styled(body[from..to].to_string(), style),
                    ]));
                }
            }
        }
        // Por frente rodando: o texto sendo escrito toma o lugar dos passos, que voltam com a próxima
        // ferramenta. Com mais de uma frente (ou uma que não é a do último turno mostrado), o nome dela
        // vem antes.
        let dim = Style::new().fg(Color::DarkGray);
        let mut going: Vec<&String> = self.partial.keys().chain(self.live.keys()).collect();
        going.sort();
        going.dedup();
        for ws in &going {
            let front = chat::front_of(ws);
            if going.len() > 1 || front != self.turn_ws {
                rows.push(Line::styled(format!("→ {front}"), dim));
            }
            match (self.partial.get(*ws), self.live.get(*ws)) {
                // Em markdown, como a resposta inteira que vai substituí-lo.
                (Some(text), _) => rows.extend(markdown::rows(text, width)),
                (None, Some(live)) => {
                    for (from, to) in wrap(live, width) {
                        rows.push(Line::styled(live[from..to].to_string(), dim));
                    }
                }
                (None, None) => {}
            }
        }
        rows
    }

    /// A linha entre a conversa e a mensagem: a frente e o que as teclas fazem agora.
    fn status(&self) -> String {
        if self.confirm_quit {
            return "Ctrl+C de novo sai · Esc continua".into();
        }
        if let Some((query, _)) = &self.search {
            return format!("busca: {query} · Ctrl+R mais antiga · Enter usa · Esc cancela");
        }
        let mut parts = vec![self.front.clone()];
        if !self.links.is_empty() {
            parts[0] += &format!(" ↔ {}", self.links.join(", "));
        }
        if self.busy {
            parts.push("pensando… · Ctrl+C para".into());
        } else {
            parts.push("/ajuda".into());
        }
        if self.top.is_some() {
            parts.push("rolada · PgDn volta".into());
        }
        parts.join(" · ")
    }

    /// A mensagem sendo escrita em linhas de tela, e onde fica o cursor (linha, coluna).
    fn input_rows(&self, width: usize) -> (Vec<Line<'static>>, (usize, usize)) {
        let lead_style = Style::new().fg(Color::Cyan).add_modifier(Modifier::BOLD);
        let cursor_style = Style::new().add_modifier(Modifier::REVERSED);
        if let Some(found) = self.found().or(self.search.as_ref().map(|_| &self.draft)) {
            let text = found.split('\n').next().unwrap_or_default().to_string();
            let line = Line::from(vec![Span::styled("↺ ", lead_style), Span::raw(text)]);
            return (vec![line], (0, 2));
        }
        let room = width.saturating_sub(2);
        let (mut rows, mut cursor, mut at) = (Vec::new(), (0, 2), 0);
        let field = &self.field;
        for line in field.text.split('\n') {
            let pieces = wrap(line, room);
            let last = pieces.len() - 1;
            for (piece, (from, to)) in pieces.into_iter().enumerate() {
                let here = field.cursor >= at + from
                    && field.cursor <= at + to
                    && (field.cursor < at + to || piece == last);
                let lead = if rows.is_empty() { "› " } else { "  " };
                let mut spans = vec![Span::styled(lead, lead_style)];
                let text = line[from..to].to_string();
                if here {
                    let col = 2 + text[..field.cursor - at - from].width();
                    cursor = (rows.len(), col);
                    let piece = Field {
                        text,
                        cursor: field.cursor - at - from,
                    };
                    spans.extend(piece.spans(Style::new(), cursor_style));
                } else {
                    spans.push(Span::raw(text));
                }
                rows.push(Line::from(spans));
            }
            at += line.len() + 1;
        }
        (rows, cursor)
    }
}

fn look(kind: Kind, text: &str) -> Style {
    match kind {
        Kind::Text | Kind::Md => Style::new(),
        Kind::Dim => Style::new().fg(Color::DarkGray),
        Kind::Warn => Style::new().fg(Color::Yellow),
        Kind::Mine => Style::new().fg(Color::Cyan),
        Kind::Card if text.starts_with("proposta ") => Style::new().add_modifier(Modifier::BOLD),
        Kind::Card if text.starts_with("Enter ") => Style::new().fg(Color::Cyan),
        Kind::Card => Style::new(),
    }
}

/// Onde `line` quebra para caber em `room` colunas, em faixas de bytes: depois do último espaço que
/// cabe, ou onde a largura acaba quando a palavra é maior que ela (o `wrap` do prompt do deck).
pub fn wrap(line: &str, room: usize) -> Vec<(usize, usize)> {
    let room = room.max(1);
    let mut pieces = Vec::new();
    let mut start = 0;
    loop {
        let (mut used, mut end, mut space) = (0, start, None);
        for (at, c) in line[start..].char_indices() {
            let width = unicode_width::UnicodeWidthChar::width(c).unwrap_or(0);
            if used + width > room {
                break;
            }
            used += width;
            end = start + at + c.len_utf8();
            if c == ' ' {
                space = Some(end);
            }
        }
        if end == line.len() {
            pieces.push((start, end));
            return pieces;
        }
        // Um caractere mais largo que a área ainda ocupa uma linha só dele.
        if end == start {
            end += line[start..].chars().next().map_or(1, char::len_utf8);
        }
        let cut = space.filter(|&cut| cut > start).unwrap_or(end);
        pieces.push((start, cut));
        start = cut;
    }
}

/// A conversa em cima, a linha de estado e a mensagem embaixo, que cresce até INPUT_ROWS linhas.
pub fn layout(area: Rect, app: &App) -> (Rect, Rect, Rect) {
    let rows = app
        .input_rows(area.width as usize)
        .0
        .len()
        .clamp(1, INPUT_ROWS) as u16;
    let input = rows.min(area.height.saturating_sub(1));
    let talk = area.height.saturating_sub(input + 1);
    (
        Rect::new(area.x, area.y, area.width, talk),
        Rect::new(area.x, area.y + talk, area.width, 1.min(area.height)),
        Rect::new(area.x, area.y + talk + 1, area.width, input),
    )
}

pub fn draw(f: &mut Frame, app: &App) {
    let (talk, status, input) = layout(f.area(), app);
    let rows = app.rows(talk.width as usize);
    let max_top = rows.len().saturating_sub(talk.height as usize);
    let top = app.top.map_or(max_top, |t| t.min(max_top));
    let shown: Vec<Line> = rows
        .into_iter()
        .skip(top)
        .take(talk.height as usize)
        .collect();
    f.render_widget(Paragraph::new(shown), talk);

    let label = format!("─ {} ", app.status());
    let fill = (status.width as usize).saturating_sub(label.width());
    let mut line = Line::styled(
        format!("{label}{}", "─".repeat(fill)),
        Style::new().fg(Color::DarkGray),
    );
    if label.width() > status.width as usize {
        line = Line::styled(
            cut_to(&label, status.width as usize),
            Style::new().fg(Color::DarkGray),
        );
    }
    f.render_widget(Paragraph::new(line), status);

    let (rows, (row, col)) = app.input_rows(input.width as usize);
    let first = (row + 1).saturating_sub(input.height as usize);
    let shown: Vec<Line> = rows
        .into_iter()
        .skip(first)
        .take(input.height as usize)
        .collect();
    f.render_widget(Paragraph::new(shown), input);
    if input.height > 0 {
        let x = input.x + (col as u16).min(input.width.saturating_sub(1));
        f.set_cursor_position(Position::new(x, input.y + (row - first) as u16));
    }
}

fn cut_to(s: &str, width: usize) -> String {
    let mut out = String::new();
    for c in s.chars() {
        if (out.as_str().width() + unicode_width::UnicodeWidthChar::width(c).unwrap_or(0)) > width {
            break;
        }
        out.push(c);
    }
    out
}

/// O histórico das mensagens, redigido, em `historico-chat.jsonl` (0600): as últimas HISTORY_MAX.
fn load_history(cfg: &Config) -> Vec<String> {
    let text = std::fs::read_to_string(cfg.data_dir.join(HISTORY_FILE)).unwrap_or_default();
    let mut all: Vec<String> = text
        .lines()
        .filter_map(|l| serde_json::from_str(l).ok())
        .collect();
    let skip = all.len().saturating_sub(HISTORY_MAX);
    all.drain(..skip);
    all
}

fn save_history(cfg: &Config, text: &str) {
    if let Ok(mut f) = crate::platform::open_private(
        std::fs::OpenOptions::new().create(true).append(true),
        &cfg.data_dir.join(HISTORY_FILE),
    ) {
        let _ = writeln!(
            f,
            "{}",
            serde_json::Value::from(redact::redact(text).into_owned())
        );
    }
}

/// Abre a TUI: o núcleo e o vigia (`watch`, desligado no demo) em threads, a tela nesta. Ao sair, o
/// terminal volta antes de esperar o turno em andamento terminar.
pub fn run(cfg: &Config, watch: bool) -> Res<()> {
    cfg.ensure_data_dir()?;
    let history = load_history(cfg);
    let (line_tx, line_rx) = channel::<In>();
    let (out_tx, out_rx) = channel::<Out>();
    let quit = AtomicBool::new(false);
    let quit = &quit;
    std::thread::scope(|s| {
        let core =
            s.spawn(move || chat::core(cfg, line_rx, out_tx, true).map_err(|e| e.to_string()));
        if watch {
            s.spawn(move || chat::watcher(cfg, quit));
        }
        let shown = screen(cfg, history, line_tx, out_rx);
        quit.store(true, Ordering::SeqCst);
        // Sair não é desistir: o pedido no meio volta quando o leme abrir.
        chat::CLOSING.store(true, Ordering::SeqCst);
        chat::STOP.store(true, Ordering::SeqCst);
        let core = core
            .join()
            .map_err(|_| "o núcleo caiu".to_string())
            .and_then(|r| r);
        shown.and(core.map_err(Into::into))
    })
}

fn screen(cfg: &Config, history: Vec<String>, lines: Sender<In>, outs: Receiver<Out>) -> Res<()> {
    let mut terminal = ratatui::init();
    let kitty = supports_keyboard_enhancement().unwrap_or(false);
    let mut stdout = std::io::stdout();
    let _ = execute!(stdout, EnableBracketedPaste);
    if kitty {
        let flags = KeyboardEnhancementFlags::DISAMBIGUATE_ESCAPE_CODES;
        let _ = execute!(stdout, PushKeyboardEnhancementFlags(flags));
    }
    let mut app = App::new(history);
    let shown = (|| -> Res<()> {
        let mut dirty = true;
        loop {
            while let Ok(o) = outs.try_recv() {
                if o == Out::Quit {
                    return Ok(());
                }
                app.out(o);
                dirty = true;
            }
            if dirty {
                terminal.draw(|f| {
                    let (talk, _, _) = layout(f.area(), &app);
                    app.view = (talk.width, talk.height);
                    draw(f, &app);
                })?;
                dirty = false;
            }
            if !event::poll(Duration::from_millis(50))? {
                continue;
            }
            dirty = true;
            match event::read()? {
                Event::Key(k) if k.kind != KeyEventKind::Release => match app.key(k) {
                    Act::Send(text) => {
                        if !text.is_empty() {
                            save_history(cfg, &text);
                        }
                        if lines
                            .send(In::Line {
                                text,
                                images: None,
                                id: None,
                                task: None,
                                click: None,
                            })
                            .is_err()
                        {
                            return Ok(());
                        }
                    }
                    Act::Interrupt => {
                        // Direto no `STOP`: o núcleo está preso no turno e não lê o canal.
                        chat::STOP.store(true, Ordering::SeqCst);
                        app.lines.push((Kind::Dim, "(interrompendo…)".into()));
                    }
                    Act::Quit => return Ok(()),
                    Act::Nothing => {}
                },
                Event::Paste(text) => app.paste(&text),
                _ => {}
            }
        }
    })();
    if kitty {
        let _ = execute!(stdout, PopKeyboardEnhancementFlags);
    }
    let _ = execute!(stdout, DisableBracketedPaste);
    ratatui::restore();
    shown
}

#[cfg(test)]
mod tests {

    /// A linha de «executando» só oferece `/cancelar-acao` quando cancela; passada a escrita, a tela
    /// diz que não dá mais, uma vez.
    #[test]
    fn the_cancel_hint_shows_only_while_it_works() {
        let mut app = App::new(vec![]);
        app.out(Out::Running {
            id: 1,
            cancel: false,
        });
        app.out(Out::Running {
            id: 2,
            cancel: true,
        });
        app.out(Out::Running {
            id: 2,
            cancel: false,
        });
        app.out(Out::Running {
            id: 2,
            cancel: false,
        });
        let said: Vec<&str> = app.lines.iter().map(|l| l.1.as_str()).collect();
        assert_eq!(
            said,
            [
                "executando…",
                "executando… (/cancelar-acao para parar)",
                "a escrita já passou do portão: não dá mais para cancelar"
            ]
        );
    }
    use super::*;
    use ratatui::Terminal;
    use ratatui::backend::TestBackend;

    fn key(code: KeyCode, modifiers: KeyModifiers) -> KeyEvent {
        KeyEvent::new(code, modifiers)
    }

    fn press(app: &mut App, code: KeyCode) -> Act {
        app.key(key(code, KeyModifiers::NONE))
    }

    fn typed(app: &mut App, text: &str) {
        for c in text.chars() {
            press(app, KeyCode::Char(c));
        }
    }

    #[test]
    fn enter_sends_and_the_other_three_break_the_line() {
        let mut app = App::new(vec![]);
        typed(&mut app, "um");
        app.key(key(KeyCode::Enter, KeyModifiers::SHIFT));
        typed(&mut app, "dois");
        app.key(key(KeyCode::Enter, KeyModifiers::ALT));
        typed(&mut app, "três\\");
        press(&mut app, KeyCode::Enter);
        typed(&mut app, "quatro");
        assert_eq!(app.field.text, "um\ndois\ntrês\nquatro");
        assert_eq!(
            press(&mut app, KeyCode::Enter),
            Act::Send("um\ndois\ntrês\nquatro".into())
        );
        assert_eq!(app.field.text, "");
        assert!(app.lines.is_empty(), "o eco vem do núcleo");
        app.out(Out::Mine {
            text: "um\ndois".into(),
            id: None,
            images: vec![],
            ws: String::new(),
        });
        assert_eq!(app.lines.last().unwrap().0, Kind::Mine);
        // A linha vazia vai vazia (decide o cartão), com ou sem turno rodando; só espaços não vai. Com
        // turno rodando, a mensagem vai do mesmo jeito: o núcleo nunca fica preso no turno.
        assert_eq!(press(&mut app, KeyCode::Enter), Act::Send(String::new()));
        typed(&mut app, "  ");
        assert_eq!(press(&mut app, KeyCode::Enter), Act::Nothing);
        app.busy = true;
        assert_eq!(press(&mut app, KeyCode::Enter), Act::Send(String::new()));
        typed(&mut app, "e a outra frente?");
        assert_eq!(
            press(&mut app, KeyCode::Enter),
            Act::Send("e a outra frente?".into())
        );
    }

    #[test]
    fn edits_like_claude_code_and_pastes_without_sending() {
        let mut app = App::new(vec![]);
        typed(&mut app, "corrige o boleto vencido");
        app.key(key(KeyCode::Backspace, KeyModifiers::ALT));
        app.key(key(KeyCode::Char('w'), KeyModifiers::CONTROL));
        assert_eq!(app.field.text, "corrige o ");
        app.key(key(KeyCode::Left, KeyModifiers::CONTROL));
        app.key(key(KeyCode::Char('a'), KeyModifiers::CONTROL));
        typed(&mut app, "só ");
        app.key(key(KeyCode::Char('e'), KeyModifiers::CONTROL));
        typed(&mut app, "x");
        assert_eq!(app.field.text, "só corrige o x");
        press(&mut app, KeyCode::Home);
        app.key(key(KeyCode::Right, KeyModifiers::ALT));
        app.key(key(KeyCode::Char('k'), KeyModifiers::CONTROL));
        assert_eq!(app.field.text, "só");
        app.key(key(KeyCode::Char('u'), KeyModifiers::CONTROL));
        app.paste("linha 1\r\nlinha 2\n\tfim");
        assert_eq!(app.field.text, "linha 1\nlinha 2\n  fim");
        assert!(app.lines.is_empty(), "colar não envia");
    }

    #[test]
    fn history_goes_back_keeps_the_draft_and_searches() {
        let mut app = App::new(vec![
            "a tabela_pedidos".into(),
            "o frete".into(),
            "e a tabela_fretes?".into(),
        ]);
        typed(&mut app, "rascunho");
        press(&mut app, KeyCode::Up);
        assert_eq!(app.field.text, "e a tabela_fretes?");
        press(&mut app, KeyCode::Up);
        press(&mut app, KeyCode::Up);
        press(&mut app, KeyCode::Up);
        assert_eq!(app.field.text, "a tabela_pedidos");
        press(&mut app, KeyCode::Down);
        press(&mut app, KeyCode::Down);
        press(&mut app, KeyCode::Down);
        assert_eq!(
            app.field.text, "rascunho",
            "volta ao que estava sendo escrito"
        );
        // Ctrl+R: a mais nova que contém o texto; de novo, a anterior; Enter a põe na linha.
        app.key(key(KeyCode::Char('r'), KeyModifiers::CONTROL));
        typed(&mut app, "tabela");
        assert_eq!(app.found().unwrap(), "e a tabela_fretes?");
        app.key(key(KeyCode::Char('r'), KeyModifiers::CONTROL));
        assert_eq!(app.found().unwrap(), "a tabela_pedidos");
        app.key(key(KeyCode::Char('r'), KeyModifiers::CONTROL));
        assert_eq!(
            app.found().unwrap(),
            "a tabela_pedidos",
            "fica na mais antiga"
        );
        press(&mut app, KeyCode::Enter);
        assert_eq!(
            (app.field.text.as_str(), app.search.is_none()),
            ("a tabela_pedidos", true)
        );
        app.key(key(KeyCode::Char('r'), KeyModifiers::CONTROL));
        press(&mut app, KeyCode::Esc);
        assert_eq!(app.field.text, "a tabela_pedidos", "Esc cancela a busca");
    }

    #[test]
    fn ctrl_c_interrupts_or_asks_and_ctrl_d_quits_empty() {
        let mut app = App::new(vec![]);
        app.busy = true;
        assert_eq!(
            app.key(key(KeyCode::Char('c'), KeyModifiers::CONTROL)),
            Act::Interrupt
        );
        assert_eq!(press(&mut app, KeyCode::Esc), Act::Interrupt);
        typed(&mut app, "/parar");
        assert_eq!(press(&mut app, KeyCode::Enter), Act::Interrupt);
        app.busy = false;
        assert_eq!(
            app.key(key(KeyCode::Char('c'), KeyModifiers::CONTROL)),
            Act::Nothing
        );
        assert!(app.status().starts_with("Ctrl+C de novo sai"));
        press(&mut app, KeyCode::Esc);
        assert!(!app.confirm_quit, "Esc continua");
        app.key(key(KeyCode::Char('c'), KeyModifiers::CONTROL));
        assert_eq!(
            app.key(key(KeyCode::Char('c'), KeyModifiers::CONTROL)),
            Act::Quit
        );
        typed(&mut app, "ab");
        press(&mut app, KeyCode::Home);
        assert_eq!(
            app.key(key(KeyCode::Char('d'), KeyModifiers::CONTROL)),
            Act::Nothing
        );
        assert_eq!(app.field.text, "b", "com texto, Ctrl+D apaga o caractere");
        press(&mut app, KeyCode::Esc);
        assert_eq!(app.field.text, "", "Esc limpa a linha");
        assert_eq!(
            app.key(key(KeyCode::Char('d'), KeyModifiers::CONTROL)),
            Act::Quit
        );
    }

    #[test]
    fn page_keys_scroll_and_the_view_stays_while_lines_arrive() {
        let mut app = App::new(vec![]);
        app.view = (40, 10);
        for i in 0..50 {
            app.out(Out::Text {
                ws: String::new(),
                text: format!("linha {i}"),
                brief: false,
            });
        }
        press(&mut app, KeyCode::PageUp);
        assert_eq!(app.top, Some(32));
        app.out(Out::Event {
            task: None,
            items: vec![],
            since: None,
            id: 1,
            at: 0,
            ws: Some("pedidos".into()),
            kind: "merge".into(),
            reference: "acme/loja#31".into(),
            line: "14:02 · pedidos · merge acme/loja#31".into(),
            open: None,
            link: None,
            detail: Vec::new(),
        });
        assert_eq!(app.top, Some(32), "rolada, a tela não anda com o que chega");
        press(&mut app, KeyCode::PageDown);
        press(&mut app, KeyCode::PageDown);
        assert_eq!(app.top, None, "no fim, volta a seguir a conversa");
    }

    /// Abrir a conversa de uma tarefa mostra o cartão dela uma vez; o evento do fim diz como abrir.
    #[test]
    fn a_task_conversation_shows_its_card_once() {
        let mut app = App::new(vec![]);
        let front = || Out::Front {
            ws: "pesquisa:a".into(),
            links: vec![],
            task: Some(crate::chat::Opened {
                id: "pesquisa:a".into(),
                kind: "pesquisa".into(),
                title: "por que duplica?".into(),
                state: "pronto".into(),
                question: "por que duplica?".into(),
                text: "Resposta direta\n\nO lote grava antes.".into(),
                back: "pedidos".into(),
                task: None,
            }),
        };
        app.out(front());
        app.out(front());
        let text: Vec<&str> = app.lines.iter().map(|(_, l)| l.as_str()).collect();
        assert_eq!(
            text,
            [
                "── conversa da tarefa «por que duplica?» · pronto · /frente volta a pedidos",
                "pergunta: por que duplica?",
                "Resposta direta",
                "",
                "O lote grava antes."
            ]
        );
        assert_eq!(app.front, "pesquisa:a");
        app.out(Out::Event {
            task: None,
            items: vec![],
            since: None,
            id: 2,
            at: 0,
            ws: Some("pedidos".into()),
            kind: "tarefa".into(),
            reference: "pesquisa:a".into(),
            line: "14:02 · pedidos · pesquisa terminou: por que duplica?".into(),
            open: Some("/abrir pesquisa:a".into()),
            link: None,
            detail: Vec::new(),
        });
        assert_eq!(
            app.lines.last().unwrap().1,
            "14:02 · pedidos · pesquisa terminou: por que duplica? · /abrir pesquisa:a"
        );
        app.out(Out::Event {
            task: None,
            items: vec![],
            since: None,
            id: 3,
            at: 0,
            ws: None,
            kind: "github".into(),
            reference: "acme/loja#21".into(),
            line: "14:05 · 1 PR com CI vermelho".into(),
            open: None,
            link: None,
            detail: vec!["acme/loja#21 «Lote» · CI vermelho".into()],
        });
        let n = app.lines.len();
        assert_eq!(
            (app.lines[n - 2].1.as_str(), app.lines[n - 1].1.as_str()),
            (
                "14:05 · 1 PR com CI vermelho",
                "  acme/loja#21 «Lote» · CI vermelho"
            )
        );
    }

    fn screen(app: &mut App, width: u16, height: u16) -> Terminal<TestBackend> {
        let mut t = Terminal::new(TestBackend::new(width, height)).unwrap();
        t.draw(|f| {
            let (talk, _, _) = layout(f.area(), app);
            app.view = (talk.width, talk.height);
            draw(f, app);
        })
        .unwrap();
        t
    }

    fn text(t: &Terminal<TestBackend>) -> Vec<String> {
        let buf = t.backend().buffer();
        (0..buf.area.height)
            .map(|y| {
                (0..buf.area.width)
                    .map(|x| buf[(x, y)].symbol())
                    .collect::<String>()
                    .trim_end()
                    .to_string()
            })
            .collect()
    }

    /// Uma conversa com o cartão, como o núcleo a manda.
    fn scene() -> App {
        let mut app = App::new(vec![]);
        let tools: Vec<String> = ["ler_slack", "entity", "propor_envio"]
            .map(String::from)
            .into();
        let card = [
            "proposta 1 · Enviar no Slack · T2",
            "  para: C0LOJA42 · no fio 1765800000.000100",
            "  │ A duplicação voltou pela importação em lote, não pelo webhook.",
            "  │ Correção no PR acme/loja#31; aviso aqui quando entrar.",
            "  por quê: o time perguntou no fio se era o mesmo erro",
            "  ⚠ turno contaminado: entrou texto de terceiros neste turno",
            "Enter envia · x recusa · e edita",
        ];
        for o in [
            Out::Mine {
                text: "responde no fio do time que a duplicação voltou por outro motivo".into(),
id: None,
                images: vec![], ws: String::new(), },
            Out::Route {
                ws: "pedidos".into(),
                why: "continua".into(),
                line: "→ pedidos · continua".into(),
                back: None,
            },
            Out::Front {
                ws: "pedidos".into(),
                links: vec![],
                task: None,
            },
            Out::Steps {
                ws: "pedidos".into(),
                tools: tools.clone(),
                line: "ler_slack 1 · entity 1 · propor_envio 1".into(),
            },
            Out::Text {
                ws: "pedidos".into(),
                text: "Li o fio: perguntaram se era o mesmo erro da semana passada. Propus a resposta abaixo; nada sai sem o seu Enter.".into(), brief: false,
},
            Out::Done {
                work: String::new(),
                ws: "pedidos".into(),
                tools,
                line: "ler_slack 1 · entity 1 · propor_envio 1 · 11,2 s · US$ 0,042".into(),
                secs: 11.2,
                cost: 0.042,
                deep: vec![],
                memory: vec![],
                interrupted: false,
                contaminated: true,
                error: None,
            },
            Out::Proposal {
                from: None,
                ws: String::new(),
                at: 0,
            tier_label: String::new(),
            bad: vec![],
            hides: None,
            opens: None,
            open: false,
            images: vec![],
            scene: None,
                alt: None,
                boards: vec![],
                once: false,
                checks: vec![],
                detail: None,
                id: 1,
                kind: "envio".into(),
                title: "Enviar no Slack".into(),
                tier: "T2".into(),
                to: "C0LOJA42 · no fio 1765800000.000100".into(),
                text: card[2..4].join("\n"),
                sent: None,
                rationale: "o time perguntou no fio se era o mesmo erro".into(),
                contaminated: true,
                needs_enter: true,
                lines: card.map(String::from).into(),
                confirm: None,
                verb: "Enviar".into(),
                doing: "Enviando…".into(),
                done: "Enviado".into(),
                summary: String::new(),
                whole: true,
                warn: None,
                swap: None,
                editable: true,
                cancelable: true,
            },
        ] {
            app.out(o);
        }
        app
    }

    #[test]
    fn fits_a_phone_and_survives_resizing() {
        let mut app = scene();
        typed(
            &mut app,
            "uma mensagem comprida que precisa quebrar em mais de uma linha",
        );
        let t = screen(&mut app, 40, 16);
        let rows = text(&t);
        assert!(rows.iter().all(|r| r.width() <= 40));
        assert!(
            rows.iter()
                .any(|r| r.starts_with("Enter envia · x recusa · e edita")),
            "{rows:#?}"
        );
        let status = rows
            .iter()
            .position(|r| r.starts_with("─ pedidos · /ajuda"))
            .expect("linha de estado");
        assert_eq!(rows[status + 1], "› uma mensagem comprida que precisa");
        assert_eq!(rows[status + 2], "  quebrar em mais de uma linha");
        assert_eq!(status + 3, 16, "a mensagem fica no fim da tela");
        // Larga e de volta estreita, sem quebrar o desenho; a mensagem continua visível.
        let wide = text(&screen(&mut app, 100, 16));
        assert!(
            wide.iter()
                .any(|r| r.starts_with("› uma mensagem comprida"))
        );
        assert!(
            rows.iter()
                .any(|r| r == "  │ A duplicação voltou pela importação"),
            "{rows:#?}"
        );
        assert!(rows.iter().any(|r| r == "  │ em lote, não pelo webhook."));
        let tiny = text(&screen(&mut app, 30, 5));
        assert_eq!(tiny[1], "─ pedidos · /ajuda ───────────", "{tiny:#?}");
        assert_eq!(
            tiny[4], "  uma linha",
            "a conversa encolhe, a mensagem fica inteira"
        );
        app.busy = true;
        assert!(
            text(&screen(&mut app, 40, 16))
                .iter()
                .any(|r| r.contains("pensando… · Ctrl+C para"))
        );
    }

    /// Fechar e reabrir a TUI, com o núcleo de verdade e o `claude` falso (nenhuma chamada ao
    /// modelo): a conversa volta; o `/clear` deixa a conversa vazia; reabrir de novo continua vazia.
    #[test]
    fn reopening_shows_the_conversation_and_clear_empties_it() {
        crate::brain::tests::use_fake_claude();
        let cfg = crate::fronts::tests::config("tui-tela");
        cfg.ensure_data_dir().unwrap();
        let shown = |inputs: Vec<In>| -> Vec<String> {
            let mut app = App::new(vec![]);
            for o in chat::tests::run(&cfg, inputs) {
                app.out(o);
            }
            text(&screen(&mut app, 60, 14))
        };
        let has = |rows: &[String], s: &str| rows.iter().any(|r| r.contains(s));
        let first = shown(vec![chat::tests::line("a tabela_pedidos duplicou?")]);
        assert!(
            has(&first, "› a tabela_pedidos duplicou?") && has(&first, "resposta 1"),
            "{first:#?}"
        );
        let again = shown(vec![]);
        assert!(
            has(&again, "› a tabela_pedidos duplicou?") && has(&again, "resposta 1"),
            "{again:#?}"
        );
        let cleared = shown(vec![chat::tests::line("/clear")]);
        let status = cleared.iter().position(|r| r.starts_with("─ ")).unwrap();
        assert!(
            cleared[..status].iter().all(String::is_empty),
            "{cleared:#?}"
        );
        let reopened = shown(vec![]);
        assert!(!has(&reopened, "tabela_pedidos"), "{reopened:#?}");
        assert!(has(&reopened, "leme · "), "só a abertura: {reopened:#?}");
        let _ = std::fs::remove_dir_all(&cfg.data_dir);
    }

    /// Palavra a palavra: a resposta cresce no fim da conversa, no lugar dos passos, já em markdown
    /// (sem os `**`), e o bloco inteiro a substitui sem repetir; o fim do turno leva o que tiver
    /// sobrado.
    #[test]
    fn the_reply_grows_while_written_and_the_whole_block_replaces_it() {
        let mut app = App::new(vec![]);
        app.out(Out::Mine {
            text: "e a fila?".into(),
            id: None,
            images: vec![],
            ws: String::new(),
        });
        app.out(Out::Busy { busy: true });
        app.out(Out::Steps {
            ws: String::new(),
            tools: vec!["recall".into()],
            line: "recall 1".into(),
        });
        for piece in ["A **fila** ", "voltou a "] {
            app.out(Out::Partial {
                ws: String::new(),
                text: piece.into(),
            });
        }
        let rows = text(&screen(&mut app, 40, 8));
        assert!(rows.iter().any(|r| r == "A fila voltou a"), "{rows:#?}");
        assert!(
            !rows.iter().any(|r| r.contains("recall 1")),
            "o texto toma o lugar dos passos: {rows:#?}"
        );
        app.out(Out::Partial {
            ws: String::new(),
            text: "andar.".into(),
        });
        app.out(Out::Text {
            ws: String::new(),
            text: "A **fila** voltou a andar.".into(),
            brief: false,
        });
        let rows = text(&screen(&mut app, 40, 8));
        assert_eq!(
            rows.iter()
                .filter(|r| r.contains("A fila voltou a andar."))
                .count(),
            1,
            "{rows:#?}"
        );
        // O texto de antes de uma ferramenta chega inteiro e fica; os passos entram embaixo.
        app.out(Out::Partial {
            ws: String::new(),
            text: "Vou ler o card.".into(),
        });
        app.out(Out::Text {
            ws: String::new(),
            text: "Vou ler o card.".into(),
            brief: true,
        });
        app.out(Out::Steps {
            ws: String::new(),
            tools: vec![],
            line: "leu os cards".into(),
        });
        let rows = text(&screen(&mut app, 40, 8));
        let at = |s: &str| rows.iter().position(|r| r.contains(s));
        assert!(at("Vou ler o card.") < at("leu os cards"), "{rows:#?}");
        assert!(at("Vou ler o card.").is_some(), "{rows:#?}");
        app.out(Out::Partial {
            ws: String::new(),
            text: "sobrou".into(),
        });
        app.out(Out::Busy { busy: false });
        assert!(app.partial.is_empty());
        assert!(!text(&screen(&mut app, 40, 8)).iter().any(|r| r == "sobrou"));
        // Um bloco só de quebras de linha não tapa os passos.
        app.out(Out::Partial {
            ws: String::new(),
            text: "\n\n".into(),
        });
        app.out(Out::Steps {
            ws: String::new(),
            tools: vec![],
            line: "leu o PR".into(),
        });
        let rows = text(&screen(&mut app, 40, 8));
        assert!(rows.iter().any(|r| r.contains("leu o PR")), "{rows:#?}");
    }

    fn color(c: Color, default: &str) -> String {
        match c {
            Color::Reset => default.into(),
            Color::DarkGray | Color::Gray => "#8a8a8a".into(),
            Color::Cyan | Color::LightCyan | Color::LightBlue => "#7fb4ff".into(),
            Color::Yellow | Color::LightYellow => "#e5c07b".into(),
            Color::Red | Color::LightRed => "#e06c75".into(),
            Color::Green | Color::LightGreen => "#98c379".into(),
            Color::Magenta | Color::LightMagenta => "#c678dd".into(),
            _ => default.into(),
        }
    }

    /// O buffer do `TestBackend` em SVG: uma célula por caractere, na grade de uma fonte monoespaçada.
    fn svg(t: &Terminal<TestBackend>) -> String {
        let buf = t.backend().buffer();
        let (cw, lh, pad) = (8.43_f64, 20.0_f64, 14.0_f64);
        let w = (f64::from(buf.area.width) * cw + 2.0 * pad).ceil();
        let h = (f64::from(buf.area.height) * lh + 2.0 * pad).ceil();
        let (fg0, bg0) = ("#e6e6e6", "#1d1f21");
        let mut s = format!(
            "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{w}\" height=\"{h}\"><rect width=\"100%\" height=\"100%\" rx=\"8\" fill=\"{bg0}\"/><g font-family=\"DejaVu Sans Mono, monospace\" font-size=\"14\">"
        );
        for y in 0..buf.area.height {
            for x in 0..buf.area.width {
                let cell = &buf[(x, y)];
                let (px, py) = (pad + f64::from(x) * cw, pad + f64::from(y) * lh);
                let (mut fg, mut bg) = (color(cell.fg, fg0), color(cell.bg, "none"));
                if cell.modifier.contains(Modifier::REVERSED) {
                    (fg, bg) = (if bg == "none" { bg0.into() } else { bg }, fg);
                }
                if bg != "none" {
                    s += &format!(
                        "<rect x=\"{px:.1}\" y=\"{py:.1}\" width=\"{cw}\" height=\"{lh}\" fill=\"{bg}\"/>"
                    );
                }
                let lined = cell
                    .modifier
                    .intersects(Modifier::UNDERLINED | Modifier::CROSSED_OUT);
                let sym = cell.symbol();
                if sym.trim().is_empty() && !lined {
                    continue;
                }
                // Um espaço sublinhado (no meio de um link) desenha o traço também.
                let sym = if sym.trim().is_empty() { "\u{a0}" } else { sym };
                let sym = sym
                    .replace('&', "&amp;")
                    .replace('<', "&lt;")
                    .replace('>', "&gt;");
                let mut look = String::new();
                for (m, attr) in [
                    (Modifier::BOLD, " font-weight=\"bold\""),
                    (Modifier::ITALIC, " font-style=\"italic\""),
                    (Modifier::UNDERLINED, " text-decoration=\"underline\""),
                    (Modifier::CROSSED_OUT, " text-decoration=\"line-through\""),
                ] {
                    if cell.modifier.contains(m) {
                        look += attr;
                    }
                }
                s += &format!(
                    "<text x=\"{px:.1}\" y=\"{:.1}\" fill=\"{fg}\"{look}>{sym}</text>",
                    py + 15.0
                );
            }
        }
        s + "</g></svg>"
    }

    /// `LEME_PICTURES=<pasta> cargo test pictures -- --ignored` grava o `/fundo` em SVG: o passo do
    /// trabalhador de pesquisa dobrado na linha do turno e o custo dele à parte no `/custo`.
    #[test]
    #[ignore]
    fn pictures_fundo() {
        let dir = std::path::PathBuf::from(std::env::var("LEME_PICTURES").expect("LEME_PICTURES"));
        let tools = ["mcp__leme__recall", "Read", "mcp__leme__aprofundar"].map(String::from);
        let step = serde_json::json!({"t": "fundo", "model": "opus", "secs": 47.6, "cost": 0.412});
        let records = [
            serde_json::json!({"ws": "pedidos", "cost": 0.032}),
            serde_json::json!({"ws": "pedidos", "cost": 0.012}),
            serde_json::json!({"t": "fundo", "ws": "pedidos", "cost": 0.412}),
            serde_json::json!({"ws": "fretes", "cost": 0.034}),
        ];
        let mut app = App::new(vec![]);
        let mut outs = vec![
            Out::Front {
                ws: "pedidos".into(),
                links: vec![],
                task: None,
            },
            Out::Mine {
                text: "/fundo por que a importação em lote duplica pedido e o webhook não?".into(),
id: None,
                images: vec![], ws: String::new(), },
            Out::Route {
                ws: "pedidos".into(),
                why: "continua".into(),
                line: "→ pedidos · continua".into(),
                back: None,
            },
            Out::Text {
                ws: "pedidos".into(),
                text: "A importação grava antes de conferir a chave: o lote abre uma transação por arquivo e só checa o número do pedido no commit (src/importacao.rs:40-58). O webhook confere a chave antes de gravar desde a acme/loja#12 (src/webhook.rs:22).".into(), brief: false,
},
            Out::Done {
                work: String::new(),
                ws: "pedidos".into(),
                tools: vec!["consulta à memória".into(), "leitura".into(), "pesquisa".into()],
                line: chat::fold(&tools, std::slice::from_ref(&step), Some((55.1, 0.444))),
                secs: 55.1,
                cost: 0.444,
                deep: vec![],
                memory: vec![],
                interrupted: false,
                contaminated: false,
                error: None,
            },
            Out::Mine {
                text: "/custo".into(),
id: None,
                images: vec![], ws: String::new(), },
        ];
        outs.extend(
            chat::cost_lines(&records, 0.456)
                .into_iter()
                .map(|text| Out::Note {
                    level: chat::Level::Text,
                    text,
                    ws: String::new(),
                }),
        );
        for o in outs {
            app.out(o);
        }
        std::fs::write(dir.join("fundo.svg"), svg(&screen(&mut app, 100, 17))).unwrap();
    }

    /// Duas frentes rodando: pedidos escrevendo e fretes ainda nos passos, e uma mensagem na fila de
    /// pedidos.
    fn two_fronts() -> App {
        let mut app = App::new(vec![]);
        let route = |ws: &str, why: &str| Out::Route {
            ws: ws.into(),
            why: why.into(),
            line: format!("→ {ws} · {why}"),
            back: None,
        };
        for o in [
            Out::Mine {
                text: "a tabela_pedidos voltou a duplicar linha?".into(),
                id: None,
                images: vec![],
                ws: String::new(),
            },
            route("pedidos", "por tabela:tabela_pedidos"),
            Out::Busy { busy: true },
            Out::Mine {
                text: "@fretes a cotação já usa a tabela_fretes?".into(),
                id: None,
                images: vec![],
                ws: String::new(),
            },
            route("fretes", "pedida com @"),
            Out::Mine {
                text: "@pedidos e a importação em lote?".into(),
                id: None,
                images: vec![],
                ws: String::new(),
            },
            Out::Front {
                ws: "pedidos".into(),
                links: vec![],
                task: None,
            },
            Out::Note {
                level: Level::Dim,
                text: "na fila de pedidos: vai quando o turno de lá terminar".into(),
                ws: String::new(),
            },
            Out::Steps {
                ws: "fretes".into(),
                tools: vec!["entity".into()],
                line: "entity 1".into(),
            },
            Out::Partial {
                ws: "pedidos".into(),
                text: "Voltou, mas não pelo mesmo motivo. A dedup".into(),
            },
        ] {
            app.out(o);
        }
        app
    }

    /// Duas frentes ao mesmo tempo: cada uma com o nome antes do que está rodando, e a resposta da que
    /// não é a do último turno mostrado vem com o nome dela; o fim de uma não leva o que é da outra.
    #[test]
    fn two_fronts_show_their_names_when_they_interleave() {
        let mut app = two_fronts();
        let rows = text(&screen(&mut app, 60, 16));
        let tail: Vec<&str> = rows
            .iter()
            .map(|r| r.trim_end())
            .filter(|r| !r.is_empty())
            .collect();
        let at = |want: &str| tail.iter().position(|r| *r == want).unwrap();
        assert!(at("→ fretes") < at("entity 1"), "{tail:#?}");
        assert!(at("→ pedidos") < at("Voltou, mas não pelo mesmo motivo. A dedup"));
        app.out(Out::Text {
            ws: "pedidos".into(),
            text: "Voltou, mas não pelo mesmo motivo.".into(),
            brief: false,
        });
        assert_eq!(
            app.lines[app.lines.len() - 2..],
            [
                (Kind::Dim, "→ pedidos".to_string()),
                (Kind::Md, "Voltou, mas não pelo mesmo motivo.".into())
            ],
            "a última rota mostrada era a de fretes"
        );
        assert!(app.partial.is_empty());
        assert_eq!(app.live["fretes"], "entity 1");
    }

    /// A troca de frente que o operador não pediu traz o caminho de volta na linha da rota.
    #[test]
    fn a_switch_the_operator_did_not_ask_says_how_to_go_back() {
        let mut app = App::new(vec![]);
        app.out(Out::Route {
            ws: "fretes".into(),
            why: "por tabela:tabela_fretes".into(),
            line: "→ fretes · por tabela:tabela_fretes".into(),
            back: Some("pedidos".into()),
        });
        assert_eq!(
            app.lines.last().unwrap(),
            &(
                Kind::Dim,
                "→ fretes · por tabela:tabela_fretes · saiu de pedidos: /mover pedidos volta"
                    .into()
            )
        );
    }

    /// `LEME_PICTURES=<pasta> cargo test pictures -- --ignored` grava a TUI em SVG com duas frentes
    /// rodando ao mesmo tempo.
    #[test]
    #[ignore]
    fn pictures_duas_frentes() {
        let dir = std::path::PathBuf::from(std::env::var("LEME_PICTURES").expect("LEME_PICTURES"));
        let mut app = two_fronts();
        typed(&mut app, "e o prazo de entrega?");
        std::fs::write(
            dir.join("tui-duas-frentes.svg"),
            svg(&screen(&mut app, 100, 17)),
        )
        .unwrap();
    }

    /// `LEME_PICTURES=<pasta> cargo test pictures -- --ignored` grava a resposta do cérebro em
    /// markdown (a do demo): título, negrito, itálico, tabela alinhada como texto, lista de tarefas,
    /// código e link.
    #[test]
    #[ignore]
    fn pictures_markdown() {
        let dir = std::path::PathBuf::from(std::env::var("LEME_PICTURES").expect("LEME_PICTURES"));
        let mut app = App::new(vec![]);
        for o in [
            Out::Front {
                ws: "pedidos".into(),
                links: vec![],
                task: None,
            },
            Out::Mine {
                text: "a tabela_pedidos voltou a duplicar linha?".into(),
id: None,
                images: vec![], ws: String::new(), },
            Out::Route {
                ws: "pedidos".into(),
                why: "por tabela:tabela_pedidos".into(),
                line: "→ pedidos · por tabela:tabela_pedidos".into(),
                back: None,
            },
            Out::Text {
                ws: "pedidos".into(),
                text: "Voltou, mas **não pelo mesmo motivo**: a dedup da acme/loja#12 trata o reenvio do webhook, e o caso de hoje é a *importação em lote*.\n\n### Onde está\n\n| PR | o quê | estado |\n|:-|:-|:-|\n| acme/loja#12 | dedup do webhook | mergeado ✓ |\n| acme/loja#31 | dedup da importação | aberto |\n\n### O que falta\n\n- [x] o webhook confere a chave desde 18/11\n- [ ] a importação grava antes de conferir (`src/importacao.rs:40-58`)\n\n```rust\nif existe(&chave)? { return Ok(()); }\n```\n\n> A correção é conferir a chave na mesma transação do lote.\n\nMais no [desenho da importação](https://example.com/loja/importacao).".into(), brief: false,
},
            Out::Done {
                work: String::new(),
                ws: "pedidos".into(),
                tools: vec!["entity".into(), "recall".into(), "recall".into()],
                line: "entity 1 · recall 2 · 2,4 s · US$ 0,031".into(),
                secs: 2.4,
                cost: 0.031,
                deep: vec![],
                memory: vec![],
                interrupted: false,
                contaminated: false,
                error: None,
            },
        ] {
            app.out(o);
        }
        std::fs::write(
            dir.join("tui-markdown.svg"),
            svg(&screen(&mut app, 100, 25)),
        )
        .unwrap();
    }

    /// `LEME_PICTURES=<pasta> cargo test pictures -- --ignored` grava a TUI em SVG: a conversa com o
    /// cartão na largura de um celular (40 colunas) e numa normal (100).
    #[test]
    #[ignore]
    fn pictures_tui() {
        let dir = std::path::PathBuf::from(std::env::var("LEME_PICTURES").expect("LEME_PICTURES"));
        let mut app = scene();
        typed(&mut app, "e manda também no canal geral?");
        std::fs::write(dir.join("tui-celular.svg"), svg(&screen(&mut app, 40, 30))).unwrap();
        std::fs::write(dir.join("tui.svg"), svg(&screen(&mut app, 100, 17))).unwrap();
    }
}
