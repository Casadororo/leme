//! A redação como estava na `main` (208b808), congelada: só o teste a usa, para conferir que a de
//! hoje não deixa passar nada que ela tirava. Não mude este arquivo.

use regex::Regex;
use std::borrow::Cow;
use std::sync::OnceLock;

pub const MARK: &str = "[redigido]";

fn rules() -> &'static [(Regex, &'static str)] {
    static R: OnceLock<Vec<(Regex, &'static str)>> = OnceLock::new();
    R.get_or_init(|| {
        [
            // Chave privada em PEM, inteira ou cortada antes do fim.
            (
                r"(?s)-----BEGIN [A-Z ]*PRIVATE KEY(?: BLOCK)?-----.*?-----END [A-Z ]*PRIVATE KEY(?: BLOCK)?-----",
                MARK,
            ),
            (
                r"-----BEGIN [A-Z ]*PRIVATE KEY(?: BLOCK)?-----(?:\s|\\[rn])*[A-Za-z0-9+/=]{16,}(?:(?:\s|\\[rn])+[A-Za-z0-9+/=]{16,})*",
                MARK,
            ),
            // Credencial em URL de qualquer esquema: usuário:senha@ ou um token longo como usuário.
            (
                r#"(?i)\b([a-z][a-z0-9+.\-]*://)[^/\s:@?#'"]*:[^/\s?#'"]+@"#,
                "${1}[redigido]@",
            ),
            (r"(?i)\b(https?://)[A-Za-z0-9_\-]{20,}@", "${1}[redigido]@"),
            (r"\bgh[pousr]_[A-Za-z0-9]{20,}", MARK),
            (r"\bgithub_pat_[A-Za-z0-9_]{20,}", MARK),
            (r"\bsk-(?:ant|proj|svcacct|admin)-[A-Za-z0-9_\-]{10,}", MARK),
            (r"\bsk-[A-Za-z0-9]{20,}", MARK),
            (r"\bAIza[A-Za-z0-9_\-]{30,}", MARK),
            (r"\bxox[a-z]-[A-Za-z0-9\-]{10,}", MARK),
            (r"\bAKIA[0-9A-Z]{16}\b", MARK),
            (
                r"\beyJ[A-Za-z0-9_\-]{10,}\.[A-Za-z0-9_\-]{10,}\.[A-Za-z0-9_\-]{10,}",
                MARK,
            ),
            (r"(?i)\b(bearer)\s+[A-Za-z0-9._\-]{20,}", "${1} [redigido]"),
            (
                r#"(?i)\b(\w*(?:token|senha|password|passwd|secret|api[_-]?key)\w*)=("[^"]*"|'[^']*'|[^\s&"'<>]+)"#,
                "${1}=[redigido]",
            ),
        ]
        .into_iter()
        .map(|(re, to)| (Regex::new(re).expect("regex de redação"), to))
        .collect()
    })
}

/// Nomes que dizem que o valor ao lado é segredo, no fim do nome do campo (`max_tokens` e
/// `token_type` não são).
const NAMES: &str = "(?:token|senha|password|passwd|password_confirmation|secret|\
                     secret_access_key|secret_?key(?:_base)?|api[_-]?key)";

/// O valor, sem as aspas, decide se é segredo mesmo.
type Looks = fn(&str) -> bool;

/// Nem marcador de exemplo (`<token>`, `$TOKEN`) nem código (`params[:x]`, `ENV["X"]`).
fn literal(v: &str) -> bool {
    !v.starts_with('$') && !v.contains(['(', '[', '{', '<'])
}

/// Para o que aparece em prosa («token: expirado»): 6 ou mais caracteres, com número ou símbolo.
fn secretlike(v: &str) -> bool {
    let v = v.trim_end_matches([',', ';', '.', ')', ':']);
    let digit = v.chars().any(|c| c.is_ascii_digit());
    // Um caminho e um atributo (`@conta.token`) são código, não o valor.
    let code = v.contains('.') && (v.contains('/') || !digit);
    v.len() >= 6 && literal(v) && !code && (digit || v.chars().any(|c| "!@#$%^&*+=~".contains(c)))
}

/// Depois de `--password` ou de `Authorization:` vem um valor; só a palavra comum não é.
fn not_a_word(v: &str) -> bool {
    v.len() >= 4 && literal(v) && !v.chars().all(|c| c.is_ascii_lowercase())
}

/// Os que só valem conforme o valor: o grupo 1 fica, o grupo 2 é o valor.
fn guarded() -> &'static [(Regex, Looks)] {
    static R: OnceLock<Vec<(Regex, Looks)>> = OnceLock::new();
    R.get_or_init(|| {
        let n = NAMES;
        let list: [(String, Looks); 5] = [
            // `Authorization: token x`.
            (
                r#"(?i)\b(authorization["']?\s*[:=]\s*["']?(?:token|basic|bearer|apikey)[ \t]+)([A-Za-z0-9._~+/=\-]+)"#.into(),
                not_a_word,
            ),
            // `--password x`.
            (
                r#"(?i)(--(?:[a-z0-9]+-)*(?:password|passwd|senha|token|secret|api-?key|secret-key)[ \t]+)("[^"\s]*"|'[^'\s]*'|[^\s"'`<>\-][^\s"'`<>]*)"#.into(),
                not_a_word,
            ),
            // `"password": "x"`: campo e valor entre aspas são dado, não frase.
            (
                format!(r#"(?i)(\\?["'][\w.\-]*{n}\\?["']\s*(?::|=>)\s*)(\\?"[^"\s\\]+\\?"|\\?'[^'\s\\]+\\?')"#),
                |_| true,
            ),
            // `password: "x1y2z3"` e `api_key = "…"`.
            (
                format!(r#"(?i)\b([\w.\-]*{n}[ \t]*(?::|=>|=)[ \t]*)("[^"\s]+"|'[^'\s]+')"#),
                secretlike,
            ),
            // `oauth_token: x1y2z3`.
            (
                format!(r#"(?i)\b([\w.\-]*{n}[ \t]*(?::|=>)[ \t]*)([^\s"'`<>\\]+)"#),
                secretlike,
            ),
        ];
        list.into_iter()
            .map(|(re, looks)| (Regex::new(&re).expect("regex de redação"), looks))
            .collect()
    })
}

pub fn redact(s: &str) -> Cow<'_, str> {
    let mut out = Cow::Borrowed(s);
    for (re, to) in rules() {
        if let Cow::Owned(o) = re.replace_all(&out, *to) {
            out = Cow::Owned(o);
        }
    }
    for (re, looks) in guarded() {
        let swapped = re.replace_all(&out, |m: &regex::Captures| {
            match looks(m[2].trim_matches(['\\', '"', '\''])) {
                true => format!("{}{MARK}", &m[1]),
                false => m[0].to_string(),
            }
        });
        if let Cow::Owned(o) = swapped {
            out = Cow::Owned(o);
        }
    }
    out
}
