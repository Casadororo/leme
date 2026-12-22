//! Redação de segredos antes de qualquer gravação (`.claude/rules/fronteira.md`).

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

#[cfg(test)]
mod tests {
    use super::redact;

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
        ] {
            assert_eq!(redact(s), s);
        }
    }
}
