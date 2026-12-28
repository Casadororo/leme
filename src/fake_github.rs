//! O GitHub de mentira do demo e dos testes: o que o `gh api` responde está em arquivos da pasta `github/`, um por
//! endereço ([`file`]), que o teste escreve e troca para andar no tempo. Sem o arquivo, é o 404 de lá. Só `std`, porque os
//! executáveis falsos dos testes o compilam sozinhos.

use std::fs;
use std::path::{Path, PathBuf};

/// O arquivo com a resposta de um endereço, a partir da pasta em que o `gh` roda.
pub fn file(run: &Path, url: &str) -> PathBuf {
    let name = url.replace(|c: char| !c.is_ascii_alphanumeric() && c != '.', "_");
    run.join("github").join(format!("{name}.json"))
}

/// `gh api …` e `gh run rerun …`: a leitura devolve o arquivo; a escrita fica em `pedidos.txt`, e a tag criada passa a
/// existir.
pub fn run(args: &[String]) {
    let here = Path::new("");
    let refused = |why: &str| {
        eprintln!("gh: {why}");
        std::process::exit(1);
    };
    if here.join("github/fora-do-ar").exists() {
        return refused("error connecting to api.github.com");
    }
    let url = args[1..].iter().find(|a| !a.starts_with('-'));
    let url = url.map(String::as_str).unwrap_or_default();
    let field = |k: &str| {
        let key = format!("{k}=");
        let found = args.iter().find_map(|a| a.strip_prefix(&key));
        found.unwrap_or_default().to_string()
    };
    if args[0] == "api" && !args.iter().any(|a| a == "-f") {
        return match fs::read_to_string(file(here, url)) {
            Ok(body) => println!("{body}"),
            Err(_) => refused("Not Found (HTTP 404)"),
        };
    }
    let log = here.join("github/pedidos.txt");
    let before = fs::read_to_string(&log).unwrap_or_default();
    let _ = fs::write(&log, format!("{before}{}\n", args.join(" ")));
    if here.join("github/recusa").exists() {
        return refused("Resource not accessible (HTTP 403)");
    }
    if url.ends_with("/git/tags") {
        println!("{{\"sha\":\"{}\"}}", "7a9".repeat(13) + "0");
    } else if let Some(repo) = url.strip_suffix("/git/refs") {
        let tag = field("ref").replace("refs/", "");
        let body = format!("{{\"object\":{{\"sha\":\"{}\"}}}}", field("sha"));
        let _ = fs::write(file(here, &format!("{repo}/git/ref/{tag}")), body);
        println!("{{}}");
    }
}
