//! Redação de segredos antes de qualquer gravação (`.claude/rules/fronteira.md`).

use regex::Regex;
use std::borrow::Cow;
use std::sync::OnceLock;

pub const MARK: &str = "[redigido]";

#[cfg(test)]
#[path = "redact_main.rs"]
mod main_208b808;

fn rules() -> &'static [(Regex, &'static str)] {
    static R: OnceLock<Vec<(Regex, &'static str)>> = OnceLock::new();
    R.get_or_init(|| {
        [
            // Chave privada em PEM cortada antes do fim; cifrada, ela tem um cabeçalho antes.
            (
                r"-----BEGIN [A-Z ]*PRIVATE KEY(?: BLOCK)?-----(?:\s|\\[rn])*(?:(?:Proc-Type|DEK-Info|Version|Comment):[^\n\\]*(?:\s|\\[rn])+)*[A-Za-z0-9+/=]{16,}(?:(?:\s|\\[rn])+[A-Za-z0-9+/=]{16,})*",
                MARK,
            ),
            // Credencial em URL de qualquer esquema: usuário:senha@ ou um token longo como usuário.
            (
                r#"(?i)\b([a-z][a-z0-9+.\-]*://)[^/\s:@?#'"]*:[^/\s?#'"]+@"#,
                "${1}[redigido]@",
            ),
            (r"(?i)\b(https?://)[A-Za-z0-9_\-]{20,}@", "${1}[redigido]@"),
            (
                r"(hooks\.slack\.com/(?:services|workflows|triggers)/)[A-Za-z0-9_/\-]{16,}",
                "${1}[redigido]",
            ),
            (r"\bgh[pousr]_[A-Za-z0-9]{20,}", MARK),
            (r"\bgithub_pat_[A-Za-z0-9_]{20,}", MARK),
            (r"\bglpat-[A-Za-z0-9_\-]{20,}", MARK),
            (r"\bnpm_[A-Za-z0-9]{30,}", MARK),
            (r"\bsk-(?:ant|proj|svcacct|admin)-[A-Za-z0-9_\-]{10,}", MARK),
            (r"\bsk-[A-Za-z0-9]{20,}", MARK),
            (r"\b[sr]k_(?:live|test)_[A-Za-z0-9]{16,}", MARK),
            (r"\bSG\.[A-Za-z0-9_\-]{16,}\.[A-Za-z0-9_\-]{16,}", MARK),
            (r"\bAIza[A-Za-z0-9_\-]{30,}", MARK),
            (r"\bya29\.[A-Za-z0-9_\-]{20,}", MARK),
            (r"\bxox[a-z]-[A-Za-z0-9\-]{10,}", MARK),
            (r"\bA[KS]IA[0-9A-Z]{16}\b", MARK),
            (
                r"\beyJ[A-Za-z0-9_\-]{10,}\.[A-Za-z0-9_\-]{10,}\.[A-Za-z0-9_\-]{10,}",
                MARK,
            ),
            (r"(?i)\b(bearer)\s+[A-Za-z0-9._\-]{20,}", "${1} [redigido]"),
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

/// Os das regras que só tiram mais: «desenha:» e «resenha:» não são senha nelas.
const NEW_NAMES: &str = "(?:token|(?:\\b|_)senha|(?-i:Senha|SENHA)|password|passwd|\
                         password_confirmation|secret|secret_access_key|secret_?key(?:_base)?|\
                         api[_-]?key|[_-](?:pass|pwd))";

/// O valor, sem as aspas, decide se é segredo mesmo.
type Looks = fn(&str) -> bool;

/// Nem marcador de exemplo (`<token>`, `$TOKEN`) nem código (`params[:x]`, `ENV["X"]`).
fn literal(v: &str) -> bool {
    !v.starts_with('$') && !v.contains(['(', '[', '{', '<'])
}

/// Sem o negrito e a pontuação em volta («**Zq7**», «x1y2,»).
fn bare(v: &str) -> &str {
    v.trim_start_matches(['*', '!'])
        .trim_end_matches([',', ';', '.', ')', ':', '!', '*'])
}

/// Sem a pontuação que fecha a frase nem o negrito.
fn ended(v: &str) -> &str {
    v.trim_end_matches([
        ',', ';', '.', ')', ':', '!', '?', ']', '}', '|', '…', '»', '*',
    ])
}

/// Código do Ruby, não o valor: um atributo (`@token`) ou nomes com maiúscula ligados por `::`.
fn code(v: &str) -> bool {
    let v = ended(v);
    let ivar = v
        .strip_prefix('@')
        .is_some_and(|r| !r.is_empty() && r.chars().all(|c| c.is_ascii_lowercase() || c == '_'));
    let constant = |part: &str| {
        part.starts_with(|c: char| c.is_ascii_uppercase())
            && part
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || "_.?!".contains(c))
    };
    ivar || (v.contains("::") && v.split("::").all(constant))
}

/// «30/12/2026» e «2026-12-30» são datas.
fn date(v: &str) -> bool {
    let v = ended(v.trim_start_matches('*'));
    let Some(sep) = v.chars().find(|c| "/-.".contains(*c)) else {
        return false;
    };
    let parts: Vec<&str> = v.split(sep).collect();
    let number = |p: &str| p.bytes().all(|b| b.is_ascii_digit());
    let year = |p: &str| p.len() == 4 && number(p) && (p.starts_with("19") || p.starts_with("20"));
    let short =
        |p: &str| (1..=2).contains(&p.len()) && number(p) && p.parse::<u8>().is_ok_and(|n| n <= 31);
    matches!(parts[..], [a, b, c]
        if (year(a) && short(b) && short(c)) || (short(a) && short(b) && year(c)))
}

/// Os textos comuns que ficam: código, data, o `Fetch` do CSRF do SAP e `OAuth2`.
fn common(v: &str) -> bool {
    code(v)
        || date(v)
        || ["fetch", "oauth2"]
            .iter()
            .any(|w| ended(v).eq_ignore_ascii_case(w))
}

/// «Token: **expirado**» diz como o token está: o negrito só fica com esse nome e essas palavras.
fn state_note(before: &str, value: &str) -> bool {
    const STATES: [&str; 17] = [
        "expirado",
        "expirada",
        "inválido",
        "inválida",
        "invalido",
        "revogado",
        "revogada",
        "vencido",
        "vencida",
        "bloqueado",
        "cancelado",
        "desativado",
        "ausente",
        "renovado",
        "expired",
        "invalid",
        "revoked",
    ];
    let name = before.trim_end_matches(|c: char| !c.is_alphabetic());
    name.to_lowercase().ends_with("token")
        && value
            .strip_prefix("**")
            .is_some_and(|w| STATES.contains(&ended(w).to_lowercase().as_str()))
}

/// Para o que aparece em prosa («token: expirado»): 6 ou mais caracteres, com número ou símbolo.
fn secretlike(v: &str) -> bool {
    let v = v.trim_end_matches([',', ';', '.', ')', ':']);
    let digit = v.chars().any(|c| c.is_ascii_digit());
    // Um caminho e um atributo (`@conta.token`) são código, não o valor.
    let path = v.contains('.') && (v.contains('/') || !digit);
    v.len() >= 6 && literal(v) && !path && (digit || v.chars().any(|c| "!@#$%^&*+=~".contains(c)))
}

/// Depois de `--password` ou de `Authorization:` vem um valor; só a palavra comum não é.
fn not_a_word(v: &str) -> bool {
    v.len() >= 4 && literal(v) && !v.chars().all(|c| c.is_ascii_lowercase())
}

/// O que a redação sempre tirou, e os textos comuns que hoje ficam. Só se acrescenta aqui o que
/// tira mais: o teste `never_shows_what_main_redacted` compara com a regra antiga.
fn kept() -> &'static [(Regex, Looks)] {
    static R: OnceLock<Vec<(Regex, Looks)>> = OnceLock::new();
    R.get_or_init(|| {
        let n = NAMES;
        compile(&[
            // `token=x`, colado, em URL, linha de comando e `.env`.
            (
                r#"(?i)\b(\w*(?:token|senha|password|passwd|secret|api[_-]?key)\w*=)("[^"]*"|'[^']*'|[^\s&"'<>]+)"#.into(),
                |v| !code(v),
            ),
            // `Authorization: token x`.
            (
                r#"(?i)\b(authorization["']?\s*[:=]\s*["']?(?:token|basic|bearer|apikey)[ \t]+)([A-Za-z0-9._~+/=\-]+)"#.into(),
                not_a_word,
            ),
            // `--password x`.
            (
                r#"(?i)(--(?:[a-z0-9]+-)*(?:password|passwd|senha|token|secret|api-?key|secret-key)[ \t]+)("[^"\s]*"|'[^'\s]*'|[^\s"'`<>\-][^\s"'`<>]*)"#.into(),
                |v| ended(v) != "não" && not_a_word(v),
            ),
            // `"password": "x"`: campo e valor entre aspas são dado, não frase.
            (
                format!(r#"(?i)(\\?["'][\w.\-]*{n}\\?["']\s*(?::|=>)\s*)(\\?"[^"\s\\]+\\?"|\\?'[^'\s\\]+\\?')"#),
                |v| !common(v),
            ),
            // `password: "x1y2z3"` e `api_key = "…"`.
            (
                format!(r#"(?i)\b([\w.\-]*{n}[ \t]*(?::|=>|=)[ \t]*)("[^"\s]+"|'[^'\s]+')"#),
                |v| secretlike(v) && !common(v),
            ),
            // `oauth_token: x1y2z3`.
            (
                format!(r#"(?i)\b([\w.\-]*{n}[ \t]*(?::|=>)[ \t]*)([^\s"'`<>\\]+)"#),
                |v| secretlike(v) && !common(v),
            ),
        ])
    })
}

/// O que se escreve no lugar do valor e não é segredo, para os formatos novos.
fn filler(v: &str) -> bool {
    [
        "fetch", "required", "bearer", "basic", "oauth2", "string", "none", "null", "true", "false",
    ]
    .iter()
    .any(|w| ended(v).eq_ignore_ascii_case(w))
}

/// Para os formatos novos: cara de segredo, e não código, data nem palavra de preenchimento.
fn likely(v: &str) -> bool {
    let v = bare(v);
    secretlike(v) && !code(v) && !date(v) && !filler(v)
}

/// Uma frase entre aspas só é segredo se tem uma palavra com cara dele, ou um número de três dígitos
/// («reinicia a cada 24 horas» fica).
fn phrase(v: &str) -> bool {
    v.contains(char::is_whitespace)
        && v.split_whitespace().any(|w| {
            let w = bare(w);
            likely(w) || (w.len() >= 3 && w.bytes().all(|b| b.is_ascii_digit()))
        })
}

/// Um nome de código: `settings.secret_key` ou `token_da_sessao`.
fn identifier(v: &str) -> bool {
    let v = v.trim_end_matches([',', ';']);
    let name = |s: &str| {
        s.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
            && s.chars()
                .all(|c| c.is_ascii_alphanumeric() || "_?&".contains(c))
    };
    (v.contains('.') && v.split('.').all(name))
        || (v.contains('_') && name(v) && !v.chars().any(|c| c.is_ascii_uppercase()))
}

/// `senha = x`: com espaços, é assim que o código escreve.
fn assigned(v: &str) -> bool {
    !identifier(v) && likely(v)
}

/// `password = "abacaxi"`: entre aspas, depois de `=`, as letras já bastam.
fn assigned_quoted(v: &str) -> bool {
    let lower = v.to_lowercase();
    // `token_field = "reset_token"` é o nome de um campo.
    let named = ["password", "passwd", "senha", "token", "secret"]
        .iter()
        .any(|w| lower.contains(w));
    let word = v.len() >= 6
        && literal(v)
        && !v.contains(char::is_whitespace)
        && !identifier(v)
        && !common(v)
        && !filler(v);
    phrase(v) || (word && !named)
}

/// `DB_PASSWORD = x` de um `.env`: qualquer valor que não seja código nem caminho.
fn env_value(v: &str) -> bool {
    let v = v.trim_end_matches([',', ';']);
    let path = v.starts_with(['/', '~', '.']);
    v.len() >= 3 && literal(v) && !path && !identifier(v) && !common(v) && !filler(v)
}

/// `Pwd=x` de uma conexão: não o `PWD=/pasta` do shell.
fn pass_value(v: &str) -> bool {
    let member = v.contains('.') && identifier(v);
    !v.is_empty() && literal(v) && !v.starts_with(['/', '~', '.']) && !member && !code(v)
}

/// `db_pass=x`: `first_pass=done` é um estado, então o valor tem número ou símbolo.
fn pass_marked(v: &str) -> bool {
    pass_value(v) && v.chars().any(|c| !c.is_alphabetic() && c != '_')
}

/// Depois de `--pwd` e `--pass`: um caminho sem número não é a senha.
fn flag_value(v: &str) -> bool {
    let path = v.starts_with(['/', '~', '.']) && !v.chars().any(|c| c.is_ascii_digit());
    v.len() >= 4 && literal(v) && !path && !v.chars().all(char::is_lowercase)
}

/// Em `curl -u` e `mysql -p` qualquer valor é a senha.
fn anything(v: &str) -> bool {
    !v.is_empty() && literal(v)
}

/// Um `Cookie:` com um valor de sessão: longo, com número, num nome que não é atributo.
fn session_cookie(v: &str) -> bool {
    v.split(';').any(|pair| {
        pair.split_once('=').is_some_and(|(name, value)| {
            let attribute = ["max-age", "expires", "path", "domain", "samesite"]
                .iter()
                .any(|a| name.trim().eq_ignore_ascii_case(a));
            let value = value.split_whitespace().next().unwrap_or_default();
            !attribute
                && value.len() >= 8
                && literal(value)
                && value.chars().any(|c| c.is_ascii_digit())
        })
    })
}

/// A senha de uma URL com `/` dentro, e não a porta seguida do caminho.
fn not_a_port(v: &str) -> bool {
    let password = v.split_once(':').map_or(v, |(_, p)| p);
    let first = password.split('/').next().unwrap_or_default();
    !first.bytes().all(|b| b.is_ascii_digit()) && literal(v)
}

/// Entre o BEGIN e o END há mesmo uma chave: os dois marcadores citados em prosa ficam.
fn has_key(v: &str) -> bool {
    v.split(|c: char| !(c.is_ascii_alphanumeric() || "+/=".contains(c)))
        .any(|run| run.len() >= 16)
}

fn compile(list: &[(String, Looks)]) -> Vec<(Regex, Looks)> {
    list.iter()
        .map(|(re, looks)| (Regex::new(re).expect("regex de redação"), *looks))
        .collect()
}

/// A chave privada inteira, antes de qualquer outra regra mexer no meio dela.
fn whole_key() -> &'static [(Regex, Looks)] {
    static R: OnceLock<Vec<(Regex, Looks)>> = OnceLock::new();
    R.get_or_init(|| {
        compile(&[(
            r"(?s)()(-----BEGIN [A-Z ]*PRIVATE KEY(?: BLOCK)?-----.*?-----END [A-Z ]*PRIVATE KEY(?: BLOCK)?-----)".into(),
            has_key,
        )])
    })
}

/// Os formatos que `kept` não pegava. O grupo 1 fica, o grupo 2 é o valor e o 3, se houver, fica.
fn added() -> &'static [(Regex, Looks)] {
    static R: OnceLock<Vec<(Regex, Looks)>> = OnceLock::new();
    R.get_or_init(|| {
        let n = NEW_NAMES;
        let quoted = r#"("[^"\n]+"|'[^'\n]+')"#;
        let loose = r#"([^\s"'`<>\\]+)"#;
        compile(&[
            // `Pwd=x` e `db_pass=x`.
            (
                r#"(?i)\b([\w.\-]*pwd=)("[^"\n]*"|'[^'\n]*'|[^\s&;"'<>]+)"#.into(),
                pass_value,
            ),
            (
                r#"(?i)\b([\w.\-]*[_-]pass=)("[^"\n]*"|'[^'\n]*'|[^\s&;"'<>]+)"#.into(),
                pass_marked,
            ),
            // `DB_PASSWORD = abc` e `SECRET_KEY = abc`: o nome de variável de ambiente.
            (
                format!(r#"\b((?:(?:[A-Z0-9]+_)*(?:API_?KEY|SECRET_KEY(?:_BASE)?|SECRET_ACCESS_KEY|PRIVATE_KEY)|(?:[A-Z0-9]+_)+(?:PASSWORD|PASSWD|PASS|PWD|SENHA|SECRET|TOKEN))[ \t]*=[ \t]*)(?:{quoted}|{loose})"#),
                env_value,
            ),
            // `--pwd x`.
            (
                r#"(?i)(--(?:[a-z0-9]+-)*(?:pwd|pass)[ \t]+)("[^"\s]*"|'[^'\s]*'|[^\s"'`<>\-][^\s"'`<>]*)"#.into(),
                flag_value,
            ),
            // `curl -u usuário:senha`.
            (
                r#"(\bcurl\b[^\n]*?[ \t](?:-u|-U|--user|--proxy-user)(?:[ \t]+|=)?["']?[^\s"':]+:)([^\s"']+)"#.into(),
                anything,
            ),
            // `mysql -psenha`, colado; `-P` é a porta.
            (
                r#"(\bmysql(?:dump|admin|import)?\b[^\n]*?[ \t]-p)([^\s"'`]+|"[^"\n]+"|'[^'\n]+')"#.into(),
                anything,
            ),
            (
                r#"(?i)\b((?:set-)?cookie["']?[ \t]*:[ \t]*["']?)([^\n"'`]+)"#.into(),
                session_cookie,
            ),
            (
                r#"(?i)\b([a-z][a-z0-9+.\-]*://)([^/\s:@?#'"]*:[^\s?#'"@]*/[^\s?#'"@]*)(@)"#.into(),
                not_a_port,
            ),
            // `"password": "uma frase"`.
            (
                format!(r#"(?i)(\\?["'][\w.\-]*{n}\\?["']\s*(?::|=>)\s*)(\\?"[^"\n\\]+\\?"|\\?'[^'\n\\]+\\?')"#),
                phrase,
            ),
            // `password: "uma frase"`.
            (
                format!(r#"(?i)\b([\w.\-]*{n}[ \t]*(?::|=>)[ \t]*){quoted}"#),
                |v| literal(v) && phrase(v),
            ),
            // `password = "abacaxi"`.
            (
                format!(r#"(?i)\b([\w.\-]*{n}[ \t]*=[ \t]*){quoted}"#),
                assigned_quoted,
            ),
            // «**Senha:** x1y2z3».
            (
                format!(r#"(?i)\b([\w.\-]*{n}(?:\*+[ \t]*(?::|=>)\**|[ \t]*(?::|=>)\*+)[ \t]*){loose}"#),
                likely,
            ),
            // `db_pass: x1y2z3`.
            (
                format!(r#"(?i)\b([\w.\-]*[_-](?:pass|pwd)[ \t]*(?::|=>)[ \t]*){loose}"#),
                likely,
            ),
            // `senha = x1y2z3`.
            (
                format!(r#"(?i)\b([\w.\-]*{n}(?:[ \t]+=[ \t]*|=[ \t]+)){loose}"#),
                assigned,
            ),
        ])
    })
}

pub fn redact(s: &str) -> Cow<'_, str> {
    let mut out = Cow::Borrowed(s);
    swap(&mut out, whole_key());
    for (re, to) in rules() {
        if let Cow::Owned(o) = re.replace_all(&out, *to) {
            out = Cow::Owned(o);
        }
    }
    swap(&mut out, kept());
    swap(&mut out, added());
    out
}

fn swap(out: &mut Cow<'_, str>, list: &[(Regex, Looks)]) {
    for (re, looks) in list {
        let swapped = re.replace_all(out, |m: &regex::Captures| {
            // O valor é o primeiro grupo depois do prefixo que casou.
            let at = if m.get(2).is_some() { 2 } else { 3 };
            let value = m[at].trim_matches(['\\', '"', '\'']);
            if state_note(&m[1], value) || !looks(value) {
                return m[0].to_string();
            }
            let tail = m.get(at + 1).map_or("", |g| g.as_str());
            format!("{}{MARK}{tail}", &m[1])
        });
        if let Cow::Owned(o) = swapped {
            *out = Cow::Owned(o);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{MARK, main_208b808, redact};

    // Os segredos de teste são montados em tempo de execução para nenhum literal parecer real.
    fn fake(prefix: &str, body: char, n: usize) -> String {
        format!("{prefix}{}", body.to_string().repeat(n))
    }

    #[test]
    fn redacts_every_kind() {
        let gh = fake(&format!("gh{}_", "p"), 'a', 36);
        let cases = [
            format!("git remote: https://{gh}@github.com/acme/loja.git"),
            "clone https://maria:s3nh4forte@git.example.com/acme/loja".to_string(),
            format!("token {gh} vazou"),
            fake(&format!("github{}pat_", "_"), 'b', 40),
            fake(&format!("sk-{}-api03-", "ant"), 'c', 30),
            fake(&format!("xo{}b-123-", "x"), 'd', 20),
            fake(&format!("AK{}", "IA"), 'E', 16),
            format!(
                "eyJ{}.eyJ{}.{}",
                "h".repeat(12),
                "p".repeat(12),
                "s".repeat(12)
            ),
            format!("Authorization: Bearer {}", "t".repeat(32)),
            "curl 'https://api.example.com/x?token=abc123&y=1'".to_string(),
            "senha=hunter2 e password=\"com espaço\"".to_string(),
            "GH_TOKEN=abc123 AWS_SECRET_ACCESS_KEY=abc123 gh pr list".to_string(),
        ];
        for c in &cases {
            let r = redact(c);
            assert!(r.contains("[redigido]"), "não redigiu: {c}");
            for secret in [gh.as_str(), "s3nh4forte", "abc123", "hunter2", "com espaço"] {
                assert!(!r.contains(secret), "sobrou segredo em: {r}");
            }
        }
        assert!(redact(&cases[0]).ends_with("[redigido]@github.com/acme/loja.git"));
        assert!(redact(&cases[10]).starts_with("senha=[redigido]"));
        assert_eq!(
            redact(&cases[11]),
            "GH_TOKEN=[redigido] AWS_SECRET_ACCESS_KEY=[redigido] gh pr list"
        );
    }

    /// Os formatos que uma conversa antiga devolvia inteiros.
    #[test]
    fn redacts_what_old_conversations_carried() {
        let v = format!("Zq{}k9", "w7".repeat(6));
        let body = "Ab3d".repeat(16);
        let pem = |end: bool| {
            let head = format!("-----BEGIN {} PRIVATE KEY-----\n{body}\n{body}\n", "RSA");
            match end {
                true => format!("{head}-----END {} PRIVATE KEY-----", "RSA"),
                false => head,
            }
        };
        let cases = [
            pem(true),
            pem(false),
            format!("{{\"password\": \"{v}\"}}"),
            format!("{{\\\"client_secret\\\":\\\"{v}\\\"}}"),
            format!("{{'api_key': '{v}'}}"),
            format!("oauth_token: {v}"),
            format!("SECRET_KEY_BASE: {v}"),
            format!("    password: \"{v}\""),
            format!("api_key = \"{v}\""),
            format!("postgres://app:{v}@db.example.com:5432/loja"),
            format!("redis://:{v}@localhost:6379/0"),
            ["chave AI", "za", &"Sy9".repeat(12)].concat(),
            format!("OPENAI: {}{v}{v}", "sk-proj-"),
            format!("curl --password {v} https://api.example.com"),
            format!("Authorization: token {v}"),
            format!("Authorization: Basic {v}"),
        ];
        for c in &cases {
            let r = redact(c);
            assert!(r.contains("[redigido]"), "não redigiu: {c}");
            for secret in [v.as_str(), body.as_str(), &"Sy9".repeat(12)] {
                assert!(!r.contains(secret), "sobrou segredo em: {r}");
            }
            assert_eq!(redact(&r), r.as_ref(), "redigir de novo não muda");
        }
    }

    /// O segredo some e o resto da linha fica.
    #[test]
    fn redacts_the_formats_that_slipped() {
        let v = format!("Zq{}k9", "w7".repeat(6));
        let word = "abacaxi".repeat(2);
        let body = "Ab3d".repeat(16);
        let key = |name: &str| format!("-----{name} {} PRIVATE KEY-----", "RSA");
        let cases = [
            format!("senha = {v}"),
            format!("SECRET_KEY = {word}"),
            format!("PASSWORD = \"password{v}\""),
            format!("DB_PASSWORD = '{word}'"),
            format!("password = \"{word}\""),
            format!("password: \"uma frase {v}\""),
            format!("DB_PASS={word}"),
            format!("Server=db;Pwd={v};"),
            format!("db_pass: {v}"),
            format!("**Senha:** {v}"),
            format!("{{\"password\": \"minha frase {v}\"}}"),
            "senha: \"minha senha 4815\"".replace("4815", &v),
            format!("conectar --pwd {v} agora"),
            format!("curl -s -u app:{word} https://api.example.com"),
            format!("mysql -h db -uroot -p{word} loja"),
            format!("postgres://app:{word}/{v}@db.example.com/loja"),
            ["chave sk", "_live_", &v, &v].concat(),
            ["glp", "at-", &v, &v].concat(),
            ["np", "m_", &body].concat(),
            ["S", "G.", &v, &v, ".", &v, &v].concat(),
            ["ya", "29.", &v, &v].concat(),
            ["AS", "IA", &"E".repeat(16)].concat(),
            format!("https://hooks.slack.com/services/T000/B000/{v}{v}"),
            format!("Cookie: _sessao={v}; tema=escuro"),
            format!(
                "{}\nProc-Type: 4,ENCRYPTED\nDEK-Info: AES-256-CBC,0F1E\n\n{body}",
                key("BEGIN")
            ),
            format!("{}\n> {body}\n{}", key("BEGIN"), key("END")),
        ];
        let ase = "E".repeat(16);
        for c in &cases {
            let r = redact(c);
            assert!(r.contains("[redigido]"), "não redigiu: {c}");
            for secret in [v.as_str(), word.as_str(), body.as_str(), ase.as_str()] {
                assert!(!r.contains(secret), "sobrou segredo em: {r}");
            }
            assert_eq!(redact(&r), r.as_ref(), "redigir de novo não muda");
        }
        assert_eq!(
            redact("Server=db;Pwd=a1b2c3;Timeout=30"),
            "Server=db;Pwd=[redigido];Timeout=30"
        );
        assert_eq!(
            redact("postgres://app:ab/cd@db.example.com/loja"),
            "postgres://[redigido]@db.example.com/loja"
        );
    }

    #[test]
    fn leaves_prose_alone() {
        for s in [
            "a senha: o operador troca na tela",
            "token: expirado",
            "password: String, token: &str, secret: Option<String>",
            "password: params[:password] e api_key: ENV[\"API_KEY\"]",
            "max_tokens: 200000 e \"token_type\": \"bearer\"",
            "use --password para informar, ou --password-stdin",
            "Authorization: Basic authentication",
            "o PEM começa com -----BEGIN PRIVATE KEY----- e termina com o END",
            "git@github.com:acme/loja.git e http://localhost:3000/x?para=a@b.com",
            "a task sk-estimator-do-time ficou para depois",
            "o Password: tmp/chaves-local/.local-token-de-9 fica fora do git",
            "public_url_token: @conta.chave_publica, e o resto",
            "a tabela tabela_pedidos duplica linhas, ver https://github.com/acme/loja/pull/12",
            "o token expira em 1 h; a senha fica no cofre",
            "commit 2d25f40 em feat/login",
            "Troca de senha: 30/12/2026",
            "senha: trocar a cada 90 dias; token: renovar em 2026-12-30T10:00",
            "Token: **expirado** e token: OAuth2",
            "'X-CSRF-Token':'Fetch'",
            "password: @password, reset_password_token: @token",
            "otp_secret_key: ROTP::Base32.random e token=Acme::Token",
            "use --password não, e --pwd /work",
            "password = current_password; secret = Rails.application.secret_key_base",
            "reset_token = SecureRandom.urlsafe_base64 e api_key = settings.api_key2",
            "input.type = \"password\"; token_field = \"reset_token\"",
            "DB_PASSWORD: senha do banco, PWD=/home/ana e SECRET_KEY = os.environ[\"X\"]",
            "curl -u \"$USUARIO:$SENHA\" e mysql -P 3306 -p loja",
            "http://localhost:3000/users/@ana e http://x.com:80/a/b@c",
            "Cookie: SameSite=Lax; Secure",
            "Cookie: SameSite=Lax; Max-Age=31536000; Path=/conta",
            "O Cookie: nome=obrigatorio do navegador",
            "first_pass=done e second_pass=skipped",
            "o protótipo os desenha: \"reinicia a cada 24 horas\" e resenha\nnova",
            "{\"password\": \"Digite sua senha\"} e Senha: \"mínimo 8 caracteres\"",
            "NFE_ACCESS_KEY = \"35261200000000000000550010000000011000000011\"",
            "entre -----BEGIN PRIVATE KEY----- e -----END PRIVATE KEY----- vai a chave",
        ] {
            assert_eq!(redact(s), s);
        }
    }

    /// `new` só tem o que `old` também tem, na mesma ordem: nada que `old` tirava voltou.
    fn within(new: &str, old: &str) -> bool {
        let (new, old) = (new.replace(MARK, ""), old.replace(MARK, ""));
        let mut rest = old.chars();
        new.chars().all(|c| rest.any(|o| o == c))
    }

    /// Os textos comuns do pedido, que a `main` furava: as únicas coisas que ficam e ela tirava.
    const COMMON: [&str; 19] = [
        "Troca de senha: 30/12/2026",
        "'X-CSRF-Token':'Fetch'",
        "password: @password",
        "reset_password_token: @token",
        "otp_secret_key: ROTP::Base32.random",
        "token: OAuth2",
        "Token: **expirado**",
        "use --password não",
        "entre -----BEGIN PRIVATE KEY----- e -----END PRIVATE KEY----- vai a chave",
        "access_token: **inválido**",
        "Token: **revogado**.",
        "Troca de senha: **30/12/2026**",
        "**token: OAuth2**",
        "Troca de senha: 30/12/2026!",
        "token: OAuth2?",
        "token: OAuth2…",
        "reset_password_token: @token]",
        "password: @password»",
        "otp_secret_key: ROTP::Base32.random|",
    ];

    #[test]
    fn bold_only_frees_the_state_of_a_token() {
        for s in [
            "Senha: **abacaxi**",
            "password: **abacaxi**",
            "novaSenha: **abacaxi**",
            "token: **abacaxi**",
            "Senha: **expirado**",
        ] {
            assert!(redact(s).contains(MARK), "{s}");
        }
    }

    /// Nomes e grafias passam pela redação da `main` e pela de hoje: a de hoje só tira mais.
    #[test]
    fn never_shows_what_main_redacted() {
        let names = "senha Senha SENHA novaSenha NovaSenha userSenha dsSenha confirmaSenha minhasenha \
            senhaAtual senha_nova desenha resenha password Password PASSWORD passwd \
            password_confirmation user.password db-password secret client_secret clientSecret \
            secret_access_key secret_key_base secretkey SECRET_KEY api_key apikey API_KEY api-key \
            token access_token accessToken TOKEN oauth_token authtoken X-CSRF-Token";
        let spellings = [
            "N=V",
            "N=\"V\"",
            "N='V'",
            "N: V",
            "N:V",
            "N : V",
            "N => V",
            "N: \"V\"",
            "N: 'V'",
            "N = \"V\"",
            "N = 'V'",
            "N=> \"V\"",
            "\"N\": \"V\"",
            "'N': 'V'",
            "{\\\"N\\\":\\\"V\\\"}",
            "N = V",
            "export N=V",
            "N: V,",
            "N: V.",
            "(N: V)",
            "**N**: V",
            "> N: V",
            "a N: V b",
            "?N=V&x=1",
        ];
        let flags = [
            "--password V",
            "--db-password V",
            "--passwd V",
            "--senha V",
            "--token V",
            "--secret V",
            "--api-key V",
            "--apikey V",
            "--secret-key V",
            "--password \"V\"",
            "--password 'V'",
            "--PASSWORD V",
            "Authorization: token V",
            "Authorization: Basic V",
            "authorization: bearer V",
            "\"Authorization\": \"Token V\"",
            "Authorization=apikey V",
            "postgres://app:V@db.example.com/loja",
            "https://V@git.example.com/x",
        ];
        let values = [
            "Zq7w7k9",
            "x1y2z3",
            "a1b2c3!",
            "p@ssw0rd",
            "ABCDEF!",
            "/Kx9abcd",
            ".Kx9abcd",
            "~Kx9abcd",
            "/abcDEF!",
            "!Ab12",
            "Ab12!!",
            "*Kx9abc",
            "Kx9abc*",
            "**Zq7k9**",
            "**abacaxi**",
            "**segredo**",
            "**a1b2**",
            "Segr::edo123",
            "segr::Edo123",
            "x1y2z3::w4",
            "@abc1def",
            "@Abc#1",
            "abc.def1",
            "99/99/2026",
            "30/12",
            "12/12/12",
            "1.2.3456",
            "Fetch1",
            "OAuth3",
            "maçãzinha",
            "abacaxi",
            "null",
            "true",
            "string",
            "Required",
            "1234567",
            "senha123",
            "password1",
            "Zq7w7k9abcdefghij1234567890",
        ];
        let body = "Ab3d".repeat(16);
        let key = |name: &str| format!("-----{name} {} PRIVATE KEY-----", "RSA");
        let (begin, end) = (key("BEGIN"), key("END"));
        let mut cases: Vec<String> = vec![
            format!("{begin}\n{body}\n{end}"),
            format!("{begin}\n{body}\n"),
            format!("{begin}\\n{body}\\n{end}"),
            format!("{begin}\n{}\n{end}", &body[..20]),
            format!("x {begin} {body} {end} y"),
            format!("Authorization: Bearer {}", "t".repeat(32)),
            format!("token {}{}", ["gh", "p_"].concat(), "a".repeat(36)),
        ];
        for v in values {
            for n in names.split_whitespace() {
                cases.extend(
                    spellings
                        .iter()
                        .map(|s| s.replace('N', "\0").replace('V', v).replace('\0', n)),
                );
            }
            cases.extend(flags.iter().map(|f| f.replace('V', v)));
        }
        let shown: Vec<&String> = cases
            .iter()
            .filter(|c| !within(&redact(c), &main_208b808::redact(c)))
            .collect();
        assert!(
            shown.is_empty(),
            "{} de {} casos, por exemplo {:?}",
            shown.len(),
            cases.len(),
            shown
                .iter()
                .step_by(shown.len() / 40 + 1)
                .collect::<Vec<_>>()
        );
        for c in COMMON {
            assert_ne!(main_208b808::redact(c), c, "a main não furava este");
            assert_eq!(redact(c), c);
        }
    }
}
