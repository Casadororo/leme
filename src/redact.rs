//! Redação de segredos antes de qualquer gravação (`.claude/rules/fronteira.md`).

use regex::Regex;
use std::borrow::Cow;
use std::sync::OnceLock;

pub const MARK: &str = "[redigido]";

fn rules() -> &'static [(Regex, &'static str)] {
    static R: OnceLock<Vec<(Regex, &'static str)>> = OnceLock::new();
    R.get_or_init(|| {
        [
            // Credencial em URL: usuário:senha@ ou um token longo como usuário.
            (
                r"(?i)\b((?:https?|git|ssh|ftp)://)[^/\s:@]+:[^/\s@]+@",
                "${1}[redigido]@",
            ),
            (r"(?i)\b(https?://)[A-Za-z0-9_\-]{20,}@", "${1}[redigido]@"),
            (r"\bgh[pousr]_[A-Za-z0-9]{20,}", MARK),
            (r"\bgithub_pat_[A-Za-z0-9_]{20,}", MARK),
            (r"\bsk-ant-[A-Za-z0-9_\-]{10,}", MARK),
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

pub fn redact(s: &str) -> Cow<'_, str> {
    let mut out = Cow::Borrowed(s);
    for (re, to) in rules() {
        if let Cow::Owned(o) = re.replace_all(&out, *to) {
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

    #[test]
    fn leaves_prose_alone() {
        for s in [
            "a tabela tabela_pedidos duplica linhas, ver https://github.com/acme/loja/pull/12",
            "o token expira em 1 h; a senha fica no cofre",
            "commit 2d25f40 em feat/login",
        ] {
            assert_eq!(redact(s), s);
        }
    }
}
