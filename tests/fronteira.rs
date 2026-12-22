//! O teste `fronteira` (`.claude/rules/fronteira.md`): nenhum termo de
//! `~/.config/leme/proibidos.txt` em arquivo versionado. Sem o arquivo (no CI), passa.

use std::process::Command;

#[test]
fn nenhum_termo_proibido_no_repositorio() {
    let Some(home) = std::env::var_os("HOME")
        .filter(|v| !v.is_empty())
        .or_else(|| std::env::var_os("USERPROFILE").filter(|v| !v.is_empty()))
    else {
        return;
    };
    let list = std::path::Path::new(&home).join(".config/leme/proibidos.txt");
    let Ok(terms) = std::fs::read_to_string(&list) else {
        println!("fronteira: sem {}, nada a conferir", list.display());
        return;
    };
    let terms: Vec<String> = terms
        .lines()
        .map(|t| t.trim().to_lowercase())
        .filter(|t| !t.is_empty() && !t.starts_with('#'))
        .collect();
    let root = env!("CARGO_MANIFEST_DIR");
    let out = Command::new("git")
        .args([
            "-C",
            root,
            "ls-files",
            "--cached",
            "--others",
            "--exclude-standard",
            "-z",
        ])
        .output()
        .expect("git ls-files");
    let mut leaks = Vec::new();
    let mut files = 0;
    for f in out.stdout.split(|b| *b == 0).filter(|f| !f.is_empty()) {
        let f = String::from_utf8_lossy(f);
        let Ok(body) = std::fs::read(std::path::Path::new(root).join(f.as_ref())) else {
            continue;
        };
        files += 1;
        let name = f.to_lowercase();
        // Imagem não se varre como texto: os bytes comprimidos formam um termo curto por acaso.
        let image = [".png", ".jpg", ".jpeg", ".gif", ".webp", ".ico", ".icns"]
            .iter()
            .any(|e| name.ends_with(e));
        let text = match image {
            true => String::new(),
            false => String::from_utf8_lossy(&body).to_lowercase(),
        };
        for t in &terms {
            if text.contains(t.as_str()) || name.contains(t.as_str()) {
                leaks.push(format!("{f}: «{t}»"));
            }
        }
    }
    println!("fronteira: {} termos em {files} arquivos", terms.len());
    assert!(
        leaks.is_empty(),
        "termos da organização no repositório:\n{}",
        leaks.join("\n")
    );
}
