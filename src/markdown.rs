//! O markdown da resposta do cérebro no terminal (`leme chat`): títulos, negrito, itálico, código em
//! linha e em bloco, listas (de tarefa também), citação, link, linha horizontal e tabela alinhada
//! como texto. HTML cru sai como texto, e uma imagem vira o texto alternativo e o link, sem carregar
//! nada. O cartão de proposta não passa por aqui: ele mostra o texto exato que vai sair.

use crate::tui::wrap;
use pulldown_cmark::{Alignment, Event, HeadingLevel, Options, Parser, Tag, TagEnd};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use unicode_width::UnicodeWidthStr;

const CODE: Style = Style::new().fg(Color::Green);
const DIM: Style = Style::new().fg(Color::DarkGray);

/// `text` em linhas de tela de `width` colunas. Markdown pela metade (a resposta ainda chegando)
/// desenha o que já dá: uma cerca de código aberta é código até o fim, um `**` sem par fica como está.
pub fn rows(text: &str, width: usize) -> Vec<Line<'static>> {
    let mut r = Render {
        width,
        ..Render::default()
    };
    let opts = Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TASKLISTS;
    for ev in Parser::new_ext(text, opts) {
        r.event(ev);
    }
    r.flush();
    r.out
}

type Cell = Vec<Span<'static>>;

#[derive(Default)]
struct Render {
    width: usize,
    out: Vec<Line<'static>>,
    /// A linha lógica em montagem, antes de quebrar na largura.
    cur: Vec<Span<'static>>,
    /// Negrito, itálico, título, link: o estilo do texto é a soma da pilha.
    styles: Vec<Style>,
    quote: usize,
    /// O próximo número de cada lista aberta (`None`, com marcador).
    lists: Vec<Option<u64>>,
    /// O marcador de cada item aberto e se ele já apareceu (a continuação recua do tamanho dele).
    items: Vec<(String, bool)>,
    code: Option<String>,
    /// A tabela em montagem: o alinhamento das colunas e as linhas de células.
    table: Option<(Vec<Alignment>, Vec<Vec<Cell>>)>,
    /// O destino de cada link aberto e onde o texto dele começa, para mostrar o endereço depois.
    link: Vec<(String, usize)>,
    gap: bool,
}

impl Render {
    fn style(&self) -> Style {
        self.styles.iter().fold(Style::new(), |a, s| a.patch(*s))
    }

    fn push(&mut self, text: &str, style: Style) {
        if let Some(code) = &mut self.code {
            code.push_str(text);
        } else if !text.is_empty() {
            self.cur.push(Span::styled(text.to_string(), style));
        }
    }

    /// Uma linha em branco entre blocos, com as barras da citação em que ela cai.
    fn open_block(&mut self) {
        if std::mem::take(&mut self.gap) && !self.out.is_empty() {
            let bars = "│ ".repeat(self.quote);
            self.out
                .push(Line::from(Span::styled(bars.trim_end().to_string(), DIM)));
        }
    }

    /// O recuo da primeira linha (com o marcador do item, se ele ainda não apareceu) e o da
    /// continuação.
    fn lead(&mut self) -> (Vec<Span<'static>>, Vec<Span<'static>>) {
        let bars = Span::styled("│ ".repeat(self.quote), DIM);
        let (mut first, mut rest) = (String::new(), String::new());
        for (marker, shown) in &mut self.items {
            let pad = " ".repeat(marker.width());
            first += if *shown { &pad } else { marker };
            rest += &pad;
            *shown = true;
        }
        (
            vec![bars.clone(), Span::raw(first)],
            vec![bars, Span::raw(rest)],
        )
    }

    /// A linha lógica em montagem, quebrada na largura, para a saída.
    fn flush(&mut self) {
        if self.cur.is_empty() {
            return;
        }
        let spans = std::mem::take(&mut self.cur);
        self.open_block();
        let (first, rest) = self.lead();
        self.wrapped(spans, first, rest);
    }

    fn wrapped(
        &mut self,
        spans: Vec<Span<'static>>,
        first: Vec<Span<'static>>,
        rest: Vec<Span<'static>>,
    ) {
        let text: String = spans.iter().map(|s| s.content.as_ref()).collect();
        let lead: usize = first.iter().map(|s| s.content.width()).sum();
        let room = self.width.saturating_sub(lead);
        for (i, (from, to)) in wrap(&text, room).into_iter().enumerate() {
            let mut line = if i == 0 { first.clone() } else { rest.clone() };
            line.extend(cut(&spans, from, to));
            self.out.push(Line::from(line));
        }
    }

    fn event(&mut self, ev: Event) {
        match ev {
            Event::Start(tag) => self.start(tag),
            Event::End(tag) => self.end(tag),
            Event::Text(t) | Event::Html(t) | Event::InlineHtml(t) => {
                // HTML cru é texto como outro qualquer; num bloco HTML, cada linha é uma linha.
                let style = self.style();
                let mut lines = t.split('\n').peekable();
                while let Some(line) = lines.next() {
                    self.push(line, style);
                    if lines.peek().is_some() && self.code.is_none() {
                        self.flush();
                    } else if lines.peek().is_some() {
                        self.push("\n", style);
                    }
                }
            }
            Event::Code(t) => self.push(&t, CODE),
            Event::InlineMath(t) | Event::DisplayMath(t) | Event::FootnoteReference(t) => {
                self.push(&t, self.style())
            }
            // Uma quebra de linha é uma quebra de linha, como no app e no Obsidian.
            Event::SoftBreak | Event::HardBreak => self.flush(),
            Event::Rule => {
                self.flush();
                self.open_block();
                let (first, _) = self.lead();
                let lead: usize = first.iter().map(|s| s.content.width()).sum();
                let mut line = first;
                line.push(Span::styled(
                    "─".repeat(self.width.saturating_sub(lead).max(1)),
                    DIM,
                ));
                self.out.push(Line::from(line));
                self.gap = true;
            }
            Event::TaskListMarker(done) => {
                if let Some((marker, _)) = self.items.last_mut() {
                    *marker = if done { "[x] " } else { "[ ] " }.into();
                }
            }
        }
    }

    fn start(&mut self, tag: Tag) {
        match tag {
            Tag::Paragraph | Tag::HtmlBlock => self.flush(),
            Tag::Heading { level, .. } => {
                self.flush();
                let style = Style::new().fg(Color::Magenta).add_modifier(Modifier::BOLD);
                self.styles.push(match level {
                    HeadingLevel::H1 => style.add_modifier(Modifier::UNDERLINED),
                    _ => style,
                });
            }
            Tag::BlockQuote(_) => {
                self.flush();
                self.open_block();
                self.quote += 1;
            }
            Tag::CodeBlock(_) => {
                self.flush();
                self.code = Some(String::new());
            }
            Tag::List(start) => {
                self.flush();
                self.lists.push(start);
            }
            Tag::Item => {
                self.flush();
                let marker = match self.lists.last_mut() {
                    Some(Some(n)) => {
                        *n += 1;
                        format!("{}. ", *n - 1)
                    }
                    _ => "• ".into(),
                };
                self.items.push((marker, false));
            }
            Tag::Table(align) => {
                self.flush();
                self.table = Some((align, Vec::new()));
            }
            Tag::TableHead | Tag::TableRow => {
                if let Some((_, rows)) = &mut self.table {
                    rows.push(Vec::new());
                }
            }
            Tag::Emphasis => self
                .styles
                .push(Style::new().add_modifier(Modifier::ITALIC)),
            Tag::Strong => self.styles.push(Style::new().add_modifier(Modifier::BOLD)),
            Tag::Strikethrough => self
                .styles
                .push(Style::new().add_modifier(Modifier::CROSSED_OUT)),
            Tag::Link { dest_url, .. } => {
                self.link.push((dest_url.to_string(), self.cur.len()));
                self.styles.push(
                    Style::new()
                        .fg(Color::Cyan)
                        .add_modifier(Modifier::UNDERLINED),
                );
            }
            // Nenhuma imagem se carrega: fica o texto alternativo, e o endereço como texto.
            Tag::Image { dest_url, .. } => {
                self.push("[imagem: ", DIM);
                self.link.push((dest_url.to_string(), usize::MAX));
                self.styles.push(Style::new());
            }
            _ => {}
        }
    }

    fn end(&mut self, tag: TagEnd) {
        match tag {
            TagEnd::Paragraph | TagEnd::HtmlBlock => {
                self.flush();
                self.gap = true;
            }
            TagEnd::Heading(_) => {
                self.flush();
                self.styles.pop();
                self.gap = true;
            }
            TagEnd::BlockQuote(_) => {
                self.flush();
                self.quote = self.quote.saturating_sub(1);
                self.gap = true;
            }
            TagEnd::CodeBlock => {
                let code = self.code.take().unwrap_or_default();
                self.open_block();
                let (mut first, mut rest) = self.lead();
                first.push(Span::raw("  "));
                rest.push(Span::raw("  "));
                for line in code.strip_suffix('\n').unwrap_or(&code).split('\n') {
                    let spans = vec![Span::styled(line.to_string(), CODE)];
                    self.wrapped(spans, first.clone(), rest.clone());
                    first.clone_from(&rest);
                }
                self.gap = true;
            }
            TagEnd::List(_) => {
                self.flush();
                self.lists.pop();
                if self.lists.is_empty() {
                    self.gap = true;
                }
            }
            TagEnd::Item => {
                self.flush();
                self.items.pop();
            }
            TagEnd::TableCell => {
                let cell = std::mem::take(&mut self.cur);
                if let Some(row) = self.table.as_mut().and_then(|(_, rows)| rows.last_mut()) {
                    row.push(cell);
                }
            }
            TagEnd::Table => self.table(),
            TagEnd::Emphasis | TagEnd::Strong | TagEnd::Strikethrough => {
                self.styles.pop();
            }
            TagEnd::Link => {
                self.styles.pop();
                if let Some((url, at)) = self.link.pop() {
                    let text: String = self.cur[at.min(self.cur.len())..]
                        .iter()
                        .map(|s| s.content.as_ref())
                        .collect();
                    // Um link que já é o endereço (`<https://…>`, `a@b.c`) não repete.
                    if text != url && format!("mailto:{text}") != url {
                        self.push(&format!(" ({url})"), DIM);
                    }
                }
            }
            TagEnd::Image => {
                self.styles.pop();
                if let Some((url, _)) = self.link.pop() {
                    self.push(&format!("] ({url})"), DIM);
                }
            }
            _ => {}
        }
    }

    /// A tabela alinhada como texto: as colunas na largura da maior célula, o cabeçalho em negrito.
    fn table(&mut self) {
        let Some((align, rows)) = self.table.take() else {
            return;
        };
        let text = |cell: &[Span]| -> usize { cell.iter().map(|s| s.content.width()).sum() };
        let cols = rows.iter().map(Vec::len).max().unwrap_or(0);
        let widths: Vec<usize> = (0..cols)
            .map(|c| {
                rows.iter()
                    .filter_map(|r| r.get(c))
                    .map(|cell| text(cell))
                    .max()
                    .unwrap_or(0)
            })
            .collect();
        self.open_block();
        for (n, row) in rows.into_iter().enumerate() {
            let mut line = Vec::new();
            for (c, w) in widths.iter().enumerate() {
                if c > 0 {
                    line.push(Span::styled(" │ ", DIM));
                }
                let cell = row.get(c).cloned().unwrap_or_default();
                let pad = w - text(&cell);
                let (left, right) = match align.get(c) {
                    Some(Alignment::Right) => (pad, 0),
                    Some(Alignment::Center) => (pad / 2, pad - pad / 2),
                    _ => (0, pad),
                };
                line.push(Span::raw(" ".repeat(left)));
                for s in cell {
                    let style = if n == 0 {
                        s.style.add_modifier(Modifier::BOLD)
                    } else {
                        s.style
                    };
                    line.push(Span::styled(s.content, style));
                }
                line.push(Span::raw(" ".repeat(right)));
            }
            let (first, rest) = self.lead();
            self.wrapped(line, first, rest);
            if n == 0 {
                let rule: Vec<String> = widths.iter().map(|w| "─".repeat(*w)).collect();
                let (first, rest) = self.lead();
                self.wrapped(vec![Span::styled(rule.join("─┼─"), DIM)], first, rest);
            }
        }
        self.gap = true;
    }
}

/// Os pedaços de `spans` entre os bytes `from` e `to` do texto deles emendado.
fn cut(spans: &[Span<'static>], from: usize, to: usize) -> Vec<Span<'static>> {
    let (mut at, mut out) = (0, Vec::new());
    for s in spans {
        let end = at + s.content.len();
        let (a, b) = (from.max(at), to.min(end));
        if a < b {
            out.push(Span::styled(s.content[a - at..b - at].to_string(), s.style));
        }
        at = end;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plain(text: &str, width: usize) -> Vec<String> {
        rows(text, width)
            .iter()
            .map(|l| l.to_string().trim_end().to_string())
            .collect()
    }

    fn style_of(text: &str, needle: &str) -> Style {
        rows(text, 80)
            .iter()
            .flat_map(|l| l.spans.clone())
            .find(|s| s.content.contains(needle))
            .unwrap_or_else(|| panic!("sem {needle}"))
            .style
    }

    #[test]
    fn inline_styles_and_headings() {
        let md = "# Título\n\nUm **negrito**, um *itálico*, ~~riscado~~ e `codigo()`.";
        assert_eq!(
            plain(md, 80),
            ["Título", "", "Um negrito, um itálico, riscado e codigo()."]
        );
        assert!(style_of(md, "Título").add_modifier.contains(Modifier::BOLD));
        assert_eq!(style_of(md, "Título").fg, Some(Color::Magenta));
        assert!(
            style_of(md, "negrito")
                .add_modifier
                .contains(Modifier::BOLD)
        );
        assert!(
            style_of(md, "itálico")
                .add_modifier
                .contains(Modifier::ITALIC)
        );
        assert!(
            style_of(md, "riscado")
                .add_modifier
                .contains(Modifier::CROSSED_OUT)
        );
        assert_eq!(style_of(md, "codigo").fg, Some(Color::Green));
        assert_eq!(plain("uma linha\noutra", 80), ["uma linha", "outra"]);
    }

    #[test]
    fn lists_nest_tasks_and_wrap_under_the_text() {
        let md = "- um item comprido que quebra\n  - dentro\n- [x] feito\n- [ ] falta\n\n3. três\n4. quatro";
        assert_eq!(
            plain(md, 20),
            [
                "• um item comprido",
                "  que quebra",
                "  • dentro",
                "[x] feito",
                "[ ] falta",
                "",
                "3. três",
                "4. quatro",
            ]
        );
    }

    #[test]
    fn quote_code_rule_and_links() {
        let md = "> citado\n>\n> de novo\n\n```rust\nfn a() {}\n  b\n```\n\n---\n\n[docs](https://ex.dev/d) e <https://ex.dev>";
        assert_eq!(
            plain(md, 12),
            [
                "│ citado",
                "│",
                "│ de novo",
                "",
                "  fn a() {}",
                "    b",
                "",
                "────────────",
                "",
                "docs",
                "(https://ex.",
                "dev/d) e",
                "https://ex.d",
                "ev",
            ]
        );
        assert_eq!(style_of(md, "docs").fg, Some(Color::Cyan));
    }

    #[test]
    fn a_table_lines_up_as_text() {
        let md = "| PR | estado |\n|:-|-:|\n| #12 | mergeado |\n| #31 | aberto |";
        assert_eq!(
            plain(md, 80),
            [
                "PR  │   estado",
                "────┼─────────",
                "#12 │ mergeado",
                "#31 │   aberto",
            ]
        );
        assert!(style_of(md, "PR").add_modifier.contains(Modifier::BOLD));
    }

    #[test]
    fn html_is_text_and_an_image_loads_nothing() {
        let md = "<script>alert(1)</script>\n\nantes <b onerror=x>b</b> ![um gato](https://ex.dev/p.png?d=segredo)";
        assert_eq!(
            plain(md, 80),
            [
                "<script>alert(1)</script>",
                "",
                "antes <b onerror=x>b</b> [imagem: um gato] (https://ex.dev/p.png?d=segredo)",
            ]
        );
    }

    #[test]
    fn half_written_markdown_draws_every_prefix() {
        let md = "# T\n\n**negr* e `cod\n\n| a | b |\n|-|-|\n| 1 | 2 |\n\n```\nfn x\n";
        for end in (0..=md.len()).filter(|&i| md.is_char_boundary(i)) {
            let shown = rows(&md[..end], 30);
            assert!(shown.iter().all(|l| l.width() <= 30), "{end}: {shown:?}");
        }
        assert_eq!(plain("```\nfn x", 30), ["  fn x"], "cerca aberta é código");
        assert_eq!(plain("um **meio", 30), ["um **meio"]);
    }
}
