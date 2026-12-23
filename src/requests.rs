//! As mensagens do operador (a tabela `request`): cada uma se grava ao chegar, com um número, antes de
//! qualquer resposta. Fechar o app, trocar de sessão ou compactar a conversa não perde nenhuma, e cada
//! uma termina com um destino: respondida, virou um trabalho ou um cartão, ou espera o operador.

use crate::{Res, redact, tasks, time};
use rusqlite::{Connection, Row, params};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

/// A ferramenta que diz o destino de um pedido: é registro do leme, e não um passo do trabalho.
pub const TOOL: &str = "mcp__leme__destino";
/// Os destinos que o cérebro diz (`destino`): o pedido está resolvido, ou alguém está com ele.
pub const FATES: [&str; 5] = ["respondido", "trabalho", "cartao", "seguido", "espera"];
/// Quem decide agora é o operador.
pub const WAITS: &str = "espera";
/// Quantas vezes o leme cobra um pedido sem destino antes de o deixar à vista, esperando o operador.
const ASKS: i64 = 2;
/// Um pedido mais velho que isto não volta sozinho à fila quando o leme abre: fica esperando o operador.
const FRESH_MS: i64 = 12 * 3_600_000;
/// Quantas vezes o leme retoma sozinho um pedido que ele lia quando fechou: um que derruba o núcleo não
/// pode subir com ele para sempre.
pub const RETRIES: i64 = 2;

#[derive(Debug, Clone, PartialEq)]
pub struct Request {
    pub n: i64,
    /// O uuid da mensagem: o da tela, e o que o CLI devolve quando o modelo a lê.
    pub id: String,
    pub ws: String,
    pub text: String,
    pub images: Vec<String>,
    pub deep: bool,
    pub at: i64,
    /// O cérebro já a leu.
    pub read: bool,
    pub fate: Option<String>,
    pub note: String,
    /// Quantas vezes ele já voltou à fila depois de lido (`RETRIES`).
    pub tries: i64,
}

/// Um pedido que espera o operador, como a tela o mostra.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export, export_to = crate::chat::PROTOCOL))]
pub struct Asking {
    pub id: String,
    pub ws: String,
    pub text: String,
    /// O que o leme precisa saber dele.
    pub note: String,
}

/// O recibo de uma mensagem do operador: para onde ela foi e o que nasceu dela.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Fate {
    pub id: String,
    pub fate: String,
    pub note: String,
    /// O id de cada tarefa, `proposta:<n>` e o de cada ordem da agenda, na ordem em que nasceram.
    pub to: Vec<String>,
}

/// Nas ligações (`born`): a mesma mensagem, que voltou à fila com outro uuid (o cérebro a levou a outra
/// frente, o `/mover`).
pub const SAME: &str = "mensagem";
/// De quantas mensagens, as últimas, o recibo ainda muda.
const RECENT: i64 = 200;

const COLUMNS: &str =
    "n, id, ws, text, images, deep, at, read_at IS NOT NULL, fate, coalesce(note, ''), tries";

fn row(r: &Row) -> rusqlite::Result<Request> {
    Ok(Request {
        n: r.get(0)?,
        id: r.get(1)?,
        ws: r.get(2)?,
        text: r.get(3)?,
        images: serde_json::from_str(&r.get::<_, String>(4)?).unwrap_or_default(),
        deep: r.get(5)?,
        at: r.get(6)?,
        read: r.get(7)?,
        fate: r.get(8)?,
        note: r.get(9)?,
        tries: r.get(10)?,
    })
}

fn list(c: &Connection, which: &str) -> Res<Vec<Request>> {
    let sql = format!("SELECT {COLUMNS} FROM request WHERE {which} ORDER BY n");
    Ok(c.prepare(&sql)?
        .query_map([], row)?
        .collect::<Result<_, _>>()?)
}

/// O número da mensagem com este uuid, se ela já chegou.
pub fn number(c: &Connection, id: &str) -> Res<Option<i64>> {
    let n = c.query_row("SELECT max(n) FROM request WHERE id = ?1", [id], |r| {
        r.get(0)
    });
    Ok(n?)
}

/// Grava a mensagem que chegou e devolve o número dela.
pub fn add(
    c: &Connection,
    id: &str,
    ws: &str,
    text: &str,
    images: &[String],
    deep: bool,
) -> Res<i64> {
    c.execute(
        "INSERT INTO request(id, ws, text, images, deep, at, core)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        params![
            id,
            ws,
            redact::redact(text),
            json!(images).to_string(),
            deep,
            time::now_ms(),
            std::process::id(),
        ],
    )?;
    Ok(c.last_insert_rowid())
}

/// As mensagens destes números, na ordem em que chegaram.
pub fn these(c: &Connection, ns: &[i64]) -> Res<Vec<Request>> {
    list(
        c,
        &format!("n IN (SELECT value FROM json_each('{}'))", json!(ns)),
    )
}

/// A mensagem `n`, que ninguém leu ainda, passa para a frente `ws`.
pub fn change(c: &Connection, n: i64, ws: &str) -> Res<()> {
    c.execute("UPDATE request SET ws = ?2 WHERE n = ?1", params![n, ws])?;
    Ok(())
}

/// Quando a mensagem `n` chegou.
pub fn came(c: &Connection, n: i64) -> Res<i64> {
    Ok(c.query_row("SELECT at FROM request WHERE n = ?1", [n], |r| r.get(0))?)
}

/// O operador disse algo à frente `ws` entre `after` e `until`.
pub fn any(c: &Connection, ws: &str, after: &Value, until: &Value) -> Res<bool> {
    Ok(c.query_row(
        "SELECT EXISTS (SELECT 1 FROM request WHERE ws = ?1 AND at > ?2 AND at <= ?3)",
        params![ws, after.as_i64(), until.as_i64()],
        |r| r.get(0),
    )?)
}

/// As mensagens da frente que chegaram depois da que abriu o turno `t`, que ele não leu e que ainda não têm resposta:
/// esperam na fila, ou uma cópia ainda decide de quem são.
pub fn unheard(c: &Connection, t: &Value) -> Res<Vec<String>> {
    let mut q = c.prepare(
        "SELECT text FROM request WHERE ws = ?1 AND fate IS NULL
           AND n > (SELECT n FROM request WHERE id = json_extract(?2, '$[0]'))
           AND id NOT IN (SELECT value FROM json_each(?2)) ORDER BY n",
    )?;
    let ids = if t["ids"].is_array() {
        t["ids"].to_string()
    } else {
        "[]".into()
    };
    let all = q.query_map(params![t["ws"].as_str(), ids], |r| r.get(0))?;
    Ok(all.collect::<Result<_, _>>()?)
}

/// O uuid da mensagem `n` como a tela a conhece: o da primeira vez que ela chegou.
pub fn origin(c: &Connection, n: i64) -> Res<String> {
    Ok(c.query_row(
        "SELECT coalesce((SELECT b.request FROM born b WHERE b.ref = r.id AND b.kind = ?2), r.id)
         FROM request r WHERE r.n = ?1",
        params![n, SAME],
        |r| r.get(0),
    )?)
}

/// `what` nasceu da mensagem `id`: um destino (`trabalho`, `cartao`, `seguido`, `agendado`), ou a ligação
/// acima. A segunda vez não muda nada.
pub fn born(c: &Connection, id: &str, what: &str, kind: &str, note: &str) -> Res<()> {
    c.execute(
        "INSERT OR IGNORE INTO born(request, ref, kind, note) VALUES (?1, ?2, ?3, ?4)",
        params![id, what, kind, note],
    )?;
    Ok(())
}

/// `born`, gravado quando a coisa já existe, na ordem em que cada uma nasce. Uma falha aqui não vira erro:
/// ele mandaria repetir o que já foi feito.
pub fn link(c: &Connection, id: Option<&str>, what: &str, kind: &str, note: &str) {
    if let Some(id) = id
        && let Err(e) = born(c, id, what, kind, note)
    {
        eprintln!("leme: não liguei a mensagem a {what}: {e}");
    }
}

/// O recibo de cada uma das últimas mensagens. O que nasceu dela diz mais do que «respondido»; o que
/// ficou com o operador, falhou ou parou continua dito. Sem destino e sem nada que nasceu, não há recibo.
pub fn fates(c: &Connection) -> Res<Vec<Fate>> {
    struct Link {
        n: i64,
        id: String,
        what: String,
        kind: String,
        note: String,
    }
    let links: Vec<Link> = c
        .prepare("SELECT n, request, ref, kind, note FROM born ORDER BY n DESC LIMIT 2000")?
        .query_map([], |r| {
            Ok(Link {
                n: r.get(0)?,
                id: r.get(1)?,
                what: r.get(2)?,
                kind: r.get(3)?,
                note: r.get(4)?,
            })
        })?
        .collect::<Result<_, _>>()?;
    let mut out: Vec<Fate> = Vec::new();
    // Só o recibo, sem o texto nem as imagens: isto roda a cada segundo.
    let recent: Vec<Fate> = c
        .prepare(
            "SELECT id, coalesce(fate, ''), coalesce(note, '') FROM request
             WHERE n > (SELECT coalesce(max(n), 0) - ?1 FROM request) ORDER BY n",
        )?
        .query_map([RECENT], |r| {
            Ok(Fate {
                id: r.get(0)?,
                fate: r.get(1)?,
                note: r.get(2)?,
                to: vec![],
            })
        })?
        .collect::<Result<_, _>>()?;
    for mut f in recent {
        if let Some(first) = links.iter().find(|l| l.kind == SAME && l.what == f.id) {
            f.id.clone_from(&first.id);
        }
        out.retain(|o| o.id != f.id);
        out.push(f);
    }
    for f in &mut out {
        let mut own: Vec<&Link> = (links.iter())
            .filter(|l| l.id == f.id && l.kind != SAME)
            .collect();
        own.sort_by_key(|l| l.n);
        f.to = own.iter().map(|l| l.what.clone()).collect();
        if !matches!(&*f.fate, WAITS | "falhou" | "parado" | "dispensado")
            && let Some(last) = own.last()
        {
            (f.fate, f.note) = (last.kind.clone(), last.note.clone());
        }
    }
    out.retain(|f| !f.fate.is_empty());
    Ok(out)
}

/// O cérebro leu a mensagem `n`. Devolve se ele já a tinha lido antes.
pub fn read(c: &Connection, n: i64) -> Res<bool> {
    let new = c.execute(
        "UPDATE request SET read_at = ?2 WHERE n = ?1 AND read_at IS NULL",
        params![n, time::now_ms()],
    )?;
    Ok(new == 0)
}

/// O turno que leu a mensagem `n` não chegou a começar (sem rede): é como se ninguém a tivesse lido.
pub fn unread(c: &Connection, n: i64) -> Res<()> {
    c.execute("UPDATE request SET read_at = NULL WHERE n = ?1", [n])?;
    Ok(())
}

/// A mensagem que a tela conhece por `id` não deu certo, e o operador a manda de novo: volta a não ter
/// destino. `None`: ela já foi, ou nunca falhou.
pub fn retry(c: &Connection, id: &str) -> Res<Option<Request>> {
    let sql = format!(
        "UPDATE request SET fate = NULL, note = NULL, asked = 0, core = ?3
         WHERE fate = 'falhou' AND n = (SELECT max(n) FROM request WHERE id = ?1
             OR id IN (SELECT ref FROM born WHERE request = ?1 AND kind = ?2))
         RETURNING {COLUMNS}"
    );
    let mut take = c.prepare(&sql)?;
    let mut rows = take.query_map(params![id, SAME, std::process::id()], row)?;
    Ok(rows.next().transpose()?)
}

/// O destino do pedido `n` antes de um turno o mudar (`undo`).
pub fn before(c: &Connection, n: i64) -> Res<Value> {
    Ok(c.query_row(
        "SELECT fate, note FROM request WHERE n = ?1",
        [n],
        |r| Ok(json!({"n": n, "fate": r.get::<_, Option<String>>(0)?, "note": r.get::<_, Option<String>>(1)?})),
    )?)
}

/// O turno disse o destino destes pedidos e voltou à fila sem responder nada: cada um volta ao que era
/// (`was`, na ordem em que mudaram). O que o operador dispensou depois fica dispensado.
pub fn undo(c: &Connection, was: &Value) -> Res<()> {
    for w in was.as_array().into_iter().flatten().rev() {
        c.execute(
            "UPDATE request SET fate = ?2, note = ?3 WHERE n = ?1 AND fate IS NOT 'dispensado'",
            params![w["n"].as_i64(), w["fate"].as_str(), w["note"].as_str()],
        )?;
    }
    Ok(())
}

/// O pedido da frente `ws` a que responde a análise que começou em `began`: o que tem as palavras `said`
/// (só um «sim», às vezes), ou o último. O que chegou depois dela é outro assunto.
pub fn asked_with(c: &Connection, ws: &str, said: &str, began: i64) -> Res<Option<Request>> {
    let mut l = list(c, "n > (SELECT max(n) - 200 FROM request)")?;
    l.retain(|r| r.ws == ws && r.at <= began);
    let at = l.iter().rposition(|r| crate::order::quotes(&r.text, said));
    Ok(at.map(|i| l.swap_remove(i)).or_else(|| l.pop()))
}

/// A análise que estava com o pedido `n` acabou: quem diz o destino dele é o turno que responde.
pub fn reopen(c: &Connection, n: i64) -> Res<()> {
    c.execute(
        "UPDATE request SET fate = NULL WHERE n = ?1 AND fate = 'trabalho'",
        [n],
    )?;
    Ok(())
}

/// O destino da mensagem `n`. Um pedido que esperava o operador muda; um resolvido fica como está.
pub fn close(c: &Connection, n: i64, fate: &str, note: &str) -> Res<bool> {
    let done = c.execute(
        "UPDATE request SET fate = ?2, note = ?3
         WHERE n = ?1 AND (fate IS NULL OR fate = 'espera')",
        params![n, fate, redact::redact(note)],
    )?;
    Ok(done == 1)
}

/// O que ficou de um núcleo que não está mais aí: o que ninguém leu volta à fila, e o que ele lia quando
/// fechou também, para ser conferido (`read`). O velho demais, e o que já voltou `RETRIES` vezes, fica
/// esperando o operador. O que um turno
/// inteiro já tratou sem dizer o destino (`asked`) não volta: o próximo turno o cobra.
///
/// `opening`: o leme acaba de abrir, e o que está com o número deste processo é de um que já saiu. Depois,
/// é o que ele mesmo atende, e só conta o de um núcleo que ainda fechava quando este abriu.
pub fn left(c: &Connection, opening: bool) -> Res<Vec<Request>> {
    let gone: Vec<i64> = c
        .prepare("SELECT DISTINCT core FROM request WHERE fate IS NULL AND asked = 0")?
        .query_map([], |r| r.get(0))?
        .collect::<Result<_, _>>()?;
    let me = std::process::id();
    let mut back = Vec::new();
    for core in gone {
        let pid = u32::try_from(core).unwrap_or(0);
        if (pid == me && !opening) || (pid != me && tasks::alive(pid, "leme")) {
            continue;
        }
        // Numa gravação só: com o app e a TUI abertos, um dos dois fica com eles.
        let sql = format!(
            "UPDATE request SET core = ?1, tries = tries + (read_at IS NOT NULL)
             WHERE fate IS NULL AND asked = 0 AND core = ?2 RETURNING {COLUMNS}"
        );
        let mut take = c.prepare(&sql)?;
        let taken = take.query_map(params![me, core], row)?;
        back.extend(taken.collect::<Result<Vec<_>, _>>()?);
    }
    back.sort_by_key(|r| r.n);
    let now = time::now_ms();
    let (fresh, old): (Vec<_>, Vec<_>) = back
        .into_iter()
        .partition(|r| now - r.at < FRESH_MS && r.tries <= RETRIES);
    for r in old {
        close(c, r.n, WAITS, "o leme fechou antes de responder")?;
    }
    Ok(fresh)
}

/// Os pedidos que esperam o operador, para a tela.
pub fn waiting(c: &Connection) -> Res<Vec<Asking>> {
    Ok(list(c, "fate = 'espera'")?
        .into_iter()
        .map(|r| Asking {
            id: r.id,
            ws: r.ws,
            text: r.text,
            note: r.note,
        })
        .collect())
}

/// O operador diz que o pedido `id` já não espera nada dele.
pub fn dismiss(c: &Connection, id: &str) -> Res<()> {
    c.execute(
        "UPDATE request SET fate = 'dispensado' WHERE id = ?1 AND fate = 'espera'",
        [id],
    )?;
    Ok(())
}

/// O fim de um turno: cada pedido dele (`own`) que o cérebro não disse para onde foi. Com um só, o próprio
/// fim do turno o diz (`fate`). Com vários, um cartão ou uma resposta não diz qual ficou de fora, então o
/// próximo turno da frente os cobra, como estes cobraram os de antes (`charged`), até `ASKS` vezes. A
/// pergunta do leme não espera por isso: fica à vista no último deles. Um turno que parou no meio não cobrou
/// nada.
pub fn settle(c: &Connection, own: &[i64], charged: &[i64], fate: &str, note: &str) -> Res<()> {
    let cut = matches!(fate, "seguido" | "falhou" | "parado");
    let ask: Vec<i64> = match (cut, own) {
        (true, _) | (_, [_]) => {
            for n in own {
                close(c, *n, fate, note)?;
            }
            charged.iter().filter(|_| !cut).copied().collect()
        }
        _ => {
            if fate == WAITS {
                c.execute(
                    "UPDATE request SET fate = ?1, note = ?2
                     WHERE n = (SELECT max(n) FROM request
                                WHERE fate IS NULL AND n IN (SELECT value FROM json_each(?3)))",
                    params![fate, redact::redact(note), json!(own).to_string()],
                )?;
            }
            own.iter().chain(charged).copied().collect()
        }
    };
    for n in ask {
        c.execute(
            "UPDATE request SET asked = asked + 1 WHERE n = ?1 AND fate IS NULL",
            [n],
        )?;
        c.execute(
            "UPDATE request SET fate = 'espera', note = 'não sei se ficou resolvido'
             WHERE n = ?1 AND fate IS NULL AND asked > ?2",
            params![n, ASKS],
        )?;
    }
    Ok(())
}

/// A linha de um pedido, para o cérebro.
fn line(r: &Request, tz: i64) -> String {
    let when = time::minute(r.at, tz);
    let text = r.text.split_whitespace().collect::<Vec<_>>().join(" ");
    let asked = match r.note.trim() {
        "" => String::new(),
        n => format!(" ({n})"),
    };
    format!(
        "\n- pedido {} ({}): «{}»{asked}",
        r.n,
        &when[11..],
        crate::context::cut(&text, 300)
    )
}

/// O que vai com a mensagem `n` que começa com os pedidos `others` ainda em outras respostas da mesma frente. Só a
/// um que chegou antes dela ela pode se juntar (`brain::JOIN`). `full`: não há vaga para mais uma resposta, e o turno
/// só diz de quem ela é.
pub fn beside(
    c: &Connection,
    others: &[i64],
    ahead: &[i64],
    n: i64,
    full: bool,
    tz: i64,
) -> Res<String> {
    let (all, queued) = (these(c, others)?, these(c, ahead)?);
    if all.is_empty() {
        return Ok(String::new());
    }
    let mut out =
        String::from("\n\n[leme · outras respostas suas, ao lado desta, cuidam agora de:");
    out.extend(all.iter().map(|r| line(r, tz)));
    if !queued.is_empty() {
        out += "\nE destes, que ainda esperam a vez na fila:";
        out.extend(queued.iter().map(|r| line(r, tz)));
    }
    out += "\nElas continuam sozinhas, também onde a conversa mostra uma ferramenta interrompida: não responda \
            nem refaça nada desses pedidos.";
    let older = all.iter().chain(&queued).filter(|r| r.n < n);
    if let Some(r) = older.max_by_key(|r| r.n) {
        out += &format!(
            " Antes de qualquer ferramenta, decida: se a mensagem acima completa, corrige, cancela ou responde \
             um deles, ou se você não tem certeza, escreva só {}: {}] (o número do pedido) e mais nada, e quem \
             cuida dele a recebe. Se é outro assunto, ou só pergunta como um deles anda, ",
            crate::brain::JOIN,
            r.n
        );
        out += &match full {
            true => format!(
                "escreva só {}: 0] e mais nada, sem usar ferramenta: ela espera a vez, porque já são \
                 respostas demais ao mesmo tempo.",
                crate::brain::JOIN
            ),
            false => "responda só a ela, como sempre, sem falar disto.".into(),
        };
    }
    out += "]";
    Ok(out)
}

/// O que o turno da frente `ws` precisa saber dos pedidos de antes: os que ficaram sem destino, que ele
/// trata agora (os números voltam para entrarem no turno), e os que esperam o operador. Os sem destino, só com
/// `charge`: dois turnos ao mesmo tempo não cobram o mesmo pedido.
pub fn prompt(
    c: &Connection,
    ws: &str,
    now: i64,
    tz: i64,
    charge: bool,
) -> Res<(String, Vec<i64>)> {
    let of = |which: &str| -> Res<Vec<Request>> {
        let mut l = list(c, which)?;
        l.retain(|r| r.ws == ws && r.n != now);
        Ok(l)
    };
    let loose = match charge {
        true => of("fate IS NULL AND read_at IS NOT NULL AND asked > 0")?,
        false => vec![],
    };
    let waits = of("fate = 'espera'")?;
    let mut out = String::new();
    if !loose.is_empty() {
        out += "\n\n[leme · ficou sem destino:";
        out.extend(loose.iter().map(|r| line(r, tz)));
        out += "\nO que ainda falta, trate junto com a mensagem acima. O que já foi tratado, só diga o \
                destino, sem repetir a resposta.]";
    }
    if !waits.is_empty() {
        out += "\n\n[leme · espera o operador:";
        out.extend(waits.iter().map(|r| line(r, tz)));
        out += "\nSe a mensagem acima responde um deles, siga com ele e diga o destino. Se não, não \
                volte ao assunto.]";
    }
    Ok((out, loose.iter().map(|r| r.n).collect()))
}

/// O que vai junto da mensagem `n` que chega com o turno rodando.
pub fn between(n: i64, first: i64, when: &str) -> String {
    format!(
        "[leme · pedido {n}, chegou às {when} com você no pedido {first}. Se corrige ou completa o que \
         você está fazendo, vale o mais novo; se é outro assunto, trate também. Responda aos dois numa \
         resposta só e diga o destino de cada um com a ferramenta destino.]"
    )
}

/// A ferramenta `destino`: só de um pedido deste turno, ou de um que esperava na mesma frente.
pub fn tool(c: &Connection, turn: &Value, args: &Value) -> Res<String> {
    let n = args["pedido"].as_i64().ok_or("falta o número do pedido")?;
    let fate = args["como"].as_str().unwrap_or_default();
    if !FATES.contains(&fate) {
        return Err(format!("como é um destes: {}", FATES.join(", ")).into());
    }
    let ws = turn["ws"].as_str().unwrap_or_default();
    let known = list(c, &format!("n = {n}"))?;
    if known.first().is_none_or(|r| r.ws != ws) {
        return Err(format!("não há pedido {n} nesta conversa").into());
    }
    if (turn["ao_lado"].as_array()).is_some_and(|l| l.contains(&n.into())) {
        return Err(format!("o pedido {n} é de outra resposta sua, que diz o destino dele").into());
    }
    let note = args["nota"].as_str().unwrap_or_default().trim();
    if fate == WAITS && note.is_empty() {
        return Err("em espera, diga em nota o que o operador decide".into());
    }
    // O que ficou esperando o operador vence o que o cérebro disse antes: o trabalho que ele deu por
    // começado pode não ter começado.
    if fate == WAITS {
        c.execute(
            "UPDATE request SET fate = NULL WHERE n = ?1 AND fate != 'dispensado'",
            [n],
        )?;
    }
    Ok(match close(c, n, fate, note)? {
        true => format!("pedido {n}: {fate}"),
        false => format!("o pedido {n} já tinha destino"),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A ferramenta `destino` só mexe em pedido da própria conversa, a espera diz o que falta, e o que
    /// já tem destino fica como está.
    #[test]
    fn a_fate_is_only_for_a_request_of_this_conversation() {
        let c = crate::db::open(std::path::Path::new(":memory:")).unwrap();
        let n = add(&c, "a", "geral", "conserta o total", &[], false).unwrap();
        let say = |ws: &str, how: &str, note: &str| {
            let args = json!({"pedido": n, "como": how, "nota": note});
            tool(&c, &json!({"ws": ws}), &args).map_err(|e| e.to_string())
        };
        assert!(
            say("fretes", "respondido", "")
                .unwrap_err()
                .contains("não há pedido")
        );
        assert!(say("geral", "espera", "").unwrap_err().contains("nota"));
        assert!(say("geral", "feito", "").is_err());
        say("geral", "espera", "Corrijo o total?").unwrap();
        assert_eq!(waiting(&c).unwrap()[0].note, "Corrijo o total?");
        // A resposta do operador chega: o pedido que esperava segue.
        say("geral", "trabalho", "").unwrap();
        assert!(waiting(&c).unwrap().is_empty());
        assert!(
            say("geral", "respondido", "")
                .unwrap()
                .contains("já tinha destino")
        );
        // O trabalho não começou, e falta uma decisão: ele volta a esperar, até o operador dispensar.
        say("geral", "espera", "Em qual repositório?").unwrap();
        assert_eq!(waiting(&c).unwrap()[0].note, "Em qual repositório?");
        dismiss(&c, "a").unwrap();
        say("geral", "espera", "E agora?").unwrap();
        assert!(waiting(&c).unwrap().is_empty());
    }

    /// O recibo leva a tudo o que nasceu da mensagem, na ordem: os três trabalhos, o cartão e depois o
    /// trabalho dele, a mensagem levada a outra frente e a que segue um pedido de antes. O que espera o
    /// operador continua dito, e a que não se sabe o que virou fica sem recibo.
    #[test]
    fn a_receipt_leads_to_everything_born_from_the_message() {
        let c = crate::db::open(std::path::Path::new(":memory:")).unwrap();
        let new = |id: &str| add(&c, id, "geral", id, &[], false).unwrap();
        let link = |id: &str, what: &str, kind: &str| born(&c, id, what, kind, "").unwrap();
        let receipt = |id: &str| {
            let mut all = fates(&c).unwrap();
            all.retain(|f| f.id == id);
            assert!(all.len() < 2, "um recibo por mensagem: {all:?}");
            all.pop().map(|f| (f.fate, f.note, f.to.join(" ")))
        };
        let is = |fate: &str, note: &str, to: &str| Some((fate.into(), note.into(), to.into()));
        let three = new("três");
        for job in ["trabalho:a", "trabalho:b", "trabalho:c", "trabalho:a"] {
            link("três", job, "trabalho");
        }
        assert_eq!(
            receipt("três"),
            is("trabalho", "", "trabalho:a trabalho:b trabalho:c")
        );
        settle(&c, &[three], &[], "respondido", "").unwrap();
        assert_eq!(receipt("três").unwrap().0, "trabalho");
        settle(&c, &[new("espera")], &[], WAITS, "Qual loja?").unwrap();
        link("espera", "trabalho:d", "trabalho");
        assert_eq!(receipt("espera"), is(WAITS, "Qual loja?", "trabalho:d"));

        new("cartão");
        link("cartão", "proposta:12", "cartao");
        assert_eq!(receipt("cartão"), is("cartao", "", "proposta:12"));
        link("cartão", "trabalho:e", "trabalho");
        assert_eq!(
            receipt("cartão"),
            is("trabalho", "", "proposta:12 trabalho:e")
        );

        new("lembra");
        born(&c, "lembra", "agenda:1", "agendado", "hoje às 17:00").unwrap();
        assert_eq!(
            receipt("lembra"),
            is("agendado", "hoje às 17:00", "agenda:1")
        );
        // Levada a outra frente, ela volta com outro uuid: na tela é a mesma.
        settle(&c, &[new("daqui")], &[], "respondido", "").unwrap();
        let there = new("de lá");
        link("daqui", "de lá", SAME);
        assert_eq!(origin(&c, there).unwrap(), "daqui");
        link("daqui", "trabalho:f", "seguido");
        assert_eq!(receipt("daqui"), is("seguido", "", "trabalho:f"));
        assert_eq!(receipt("de lá"), None);
        new("muda");
        assert_eq!(receipt("muda"), None);
    }

    /// Dois pedidos num turno em que saiu um cartão, sem o cérebro dizer de qual: nenhum se dá por
    /// resolvido. O pedido sozinho de um turno se resolve por ele, mesmo que o turno cobre outros.
    #[test]
    fn one_card_does_not_settle_two_requests() {
        let c = crate::db::open(std::path::Path::new(":memory:")).unwrap();
        let new = |id: &str| add(&c, id, "geral", id, &[], false).unwrap();
        let fates = || -> Vec<Option<String>> {
            list(&c, "true")
                .unwrap()
                .into_iter()
                .map(|r| r.fate)
                .collect()
        };
        let (a, b) = (new("a"), new("b"));
        settle(&c, &[a, b], &[], "cartao", "").unwrap();
        assert_eq!(fates(), [None, None]);
        let d = new("d");
        settle(&c, &[d], &[a, b], "respondido", "").unwrap();
        assert_eq!(fates(), [None, None, Some("respondido".into())]);
        // O turno que falhou não cobrou ninguém.
        let e = new("e");
        settle(&c, &[e], &[a, b], "falhou", "").unwrap();
        assert_eq!(fates()[..2], [None, None]);
        settle(&c, &[new("f")], &[a, b], "respondido", "").unwrap();
        assert_eq!(waiting(&c).unwrap().len(), 2);
        // A pergunta do leme aparece já, no último que ficou sem destino.
        let (g, h) = (new("g"), new("h"));
        settle(&c, &[g, h], &[], WAITS, "Corrijo as duas?").unwrap();
        assert_eq!(fates()[5..], [None, Some(WAITS.into())]);
        assert_eq!(waiting(&c).unwrap()[2].note, "Corrijo as duas?");
    }

    /// A análise que um «sim» abriu responde ao «sim», e não ao que chegou depois nem à pergunta que espera
    /// o operador; a pontuação da citação não conta.
    #[test]
    fn an_analysis_finds_the_request_that_opened_it() {
        let c = crate::db::open(std::path::Path::new(":memory:")).unwrap();
        let new = |text: &str, at: i64| {
            let n = add(&c, text, "geral", text, &[], false).unwrap();
            c.execute("UPDATE request SET at = ?2 WHERE n = ?1", [n, at])
                .unwrap();
            n
        };
        let long = new("arruma, na loja, o frete", 10);
        let yes = new("sim", 20);
        let later = new("arruma o total, sim?", 40);
        let find = |said: &str, began: i64| {
            let r = asked_with(&c, "geral", said, began).unwrap();
            r.unwrap().n
        };
        assert_eq!(find("sim", 30), yes);
        assert_eq!(find("arruma na loja o frete", 30), long);
        assert_eq!(find("palavras de ninguém", 30), yes, "o último de antes");
        assert_eq!(find("arruma o total", 50), later);
    }

    /// O pedido que o leme lia quando fechou volta sozinho duas vezes; na terceira, espera o operador.
    #[test]
    fn a_request_that_takes_leme_down_stops_coming_back() {
        let c = crate::db::open(std::path::Path::new(":memory:")).unwrap();
        let n = add(&c, "a", "geral", "conserta o total", &[], false).unwrap();
        for back in [1, 1, 0] {
            read(&c, n).unwrap();
            assert_eq!(left(&c, true).unwrap().len(), back);
        }
        assert_eq!(waiting(&c).unwrap().len(), 1);
    }
}
