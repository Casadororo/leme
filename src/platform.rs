//! O que muda entre Unix e Windows (permissões privadas, grupo de processos, aleatório do sistema,
//! conferência de processo vivo, nome de arquivo seguro no NTFS, comando de hook e resolução de
//! executável). Tudo sem crates extras (`.claude/rules/dependencias.md`).

use crate::Res;
use std::fs::{File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

/// A pasta pessoal do operador: `HOME` primeiro (testes e Unix), com fallback para `USERPROFILE` no
/// Windows.
pub fn home_dir() -> Option<PathBuf> {
    let env = |k: &str| {
        std::env::var_os(k)
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
    };
    #[cfg(windows)]
    {
        env("HOME").or_else(|| env("USERPROFILE"))
    }
    #[cfg(not(windows))]
    {
        env("HOME")
    }
}

/// Cria a pasta (e as de cima) com permissão 0700 no Unix; no Windows usa `create_dir_all`.
pub fn create_dir_private(path: &Path) -> io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        std::fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(path)
    }
    #[cfg(not(unix))]
    {
        std::fs::create_dir_all(path)
    }
}

/// Garante permissão 0700 numa pasta já existente no Unix; no Windows não faz nada.
pub fn set_dir_private(path: &Path) -> io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o700))
    }
    #[cfg(not(unix))]
    {
        let _ = path;
        Ok(())
    }
}

/// Abre um arquivo com permissão 0600 no Unix; no Windows abre direto.
pub fn open_private(opts: &mut OpenOptions, path: &Path) -> io::Result<File> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600).open(path)
    }
    #[cfg(not(unix))]
    {
        opts.open(path)
    }
}

/// Troca o arquivo inteiro de uma vez (0600): escreve ao lado e renomeia, para quem lê nunca pegar meio
/// arquivo. Cada gravação tem o seu arquivo ao lado: com um nome fixo, ou um só por processo, duas
/// threads gravando juntas tiravam o arquivo uma da outra, e a segunda falhava com «No such file or
/// directory». `sync` só no que não pode voltar ao que era depois de uma queda da máquina.
pub fn replace(path: &Path, text: &str, sync: bool) -> io::Result<()> {
    static SEQ: AtomicU64 = AtomicU64::new(0);
    let n = SEQ.fetch_add(1, Ordering::Relaxed);
    let tmp = path.with_extension(format!("{}-{n}.novo", std::process::id()));
    let write = || {
        let mut f = open_private(
            OpenOptions::new().write(true).create(true).truncate(true),
            &tmp,
        )?;
        f.write_all(text.as_bytes())?;
        if sync {
            f.sync_all()?;
        }
        drop(f);
        patient(|| std::fs::rename(&tmp, path))
    };
    write().inspect_err(|_| {
        let _ = std::fs::remove_file(&tmp);
    })
}

/// Lê um arquivo que o `replace` grava: no instante da troca, o Windows pode negar o acesso a ele.
pub fn read(path: &Path) -> io::Result<String> {
    patient(|| std::fs::read_to_string(path))
}

/// No Windows, um arquivo que outro abriu ou está trocando neste instante responde «Access is denied»
/// (5) ou «being used by another process» (32): tenta de novo por até 200 ms. No Unix, uma vez só.
pub(crate) fn patient<T>(mut f: impl FnMut() -> io::Result<T>) -> io::Result<T> {
    let mut left = if cfg!(windows) { 40 } else { 0 };
    loop {
        match f() {
            Err(e) if left > 0 && matches!(e.raw_os_error(), Some(5 | 32)) => {
                left -= 1;
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            done => return done,
        }
    }
}

/// Marca o arquivo como executável (0755) no Unix; no Windows não faz nada.
pub fn set_executable(path: &Path) -> io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755))
    }
    #[cfg(not(unix))]
    {
        let _ = path;
        Ok(())
    }
}

/// Impede que processos filhos herdem os tubos de stdin/stdout do processo atual no Windows (no
/// `leme serve` e no `leme mcp`, um filho em segundo plano como `leme pesquisa` ou `leme sessao`
/// não pode segurar aberto o stdout JSON do pai).
pub fn no_inherit_stdio() {
    #[cfg(windows)]
    {
        use core::ffi::c_void;
        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn GetStdHandle(which: u32) -> *mut c_void;
            fn SetHandleInformation(handle: *mut c_void, mask: u32, flags: u32) -> i32;
        }
        const STD_INPUT_HANDLE: u32 = (-10i32) as u32;
        const STD_OUTPUT_HANDLE: u32 = (-11i32) as u32;
        const HANDLE_FLAG_INHERIT: u32 = 0x0000_0001;
        // SAFETY: desliga apenas a herança dos handles padrão deste processo.
        unsafe {
            for which in [STD_INPUT_HANDLE, STD_OUTPUT_HANDLE] {
                let h = GetStdHandle(which);
                if !h.is_null() && h as isize != -1 {
                    SetHandleInformation(h, HANDLE_FLAG_INHERIT, 0);
                }
            }
        }
    }
}

/// Evita abrir janela de console no Windows ao subir processo filho a partir do app desktop.
pub fn no_window(cmd: &mut Command) -> &mut Command {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW)
    }
    #[cfg(not(windows))]
    {
        cmd
    }
}

/// Separa o processo filho do grupo do terminal (o Ctrl+C fica só no leme; no Windows também evita
/// abrir janela de console quando o app desktop sobe o núcleo).
pub fn detach(cmd: &mut Command) -> &mut Command {
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        cmd.process_group(0)
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NEW_PROCESS_GROUP | CREATE_NO_WINDOW)
    }
    #[cfg(not(any(unix, windows)))]
    {
        cmd
    }
}

/// O fuso da máquina agora, em horas, para quando o `config.toml` não diz `fuso_horas`.
// ponytail: fuso de meia hora arredonda, e o horário de verão é o de quando o leme subiu.
pub fn tz_hours() -> i64 {
    #[cfg(unix)]
    let seconds = {
        use core::ffi::{c_char, c_int, c_long};
        #[repr(C)]
        struct Tm {
            fields: [c_int; 9],
            gmtoff: c_long,
            zone: *const c_char,
        }
        unsafe extern "C" {
            fn time(t: *mut c_long) -> c_long;
            fn tzset();
            fn localtime_r(t: *const c_long, out: *mut Tm) -> *mut Tm;
        }
        let mut tm = Tm {
            fields: [0; 9],
            gmtoff: 0,
            zone: std::ptr::null(),
        };
        // SAFETY: `tm` tem o desenho da `struct tm` do glibc, do musl e do macOS em 64 bits, e os
        // ponteiros valem durante as chamadas.
        unsafe {
            tzset();
            let now = time(std::ptr::null_mut());
            if localtime_r(&now, &mut tm).is_null() {
                return 0;
            }
        }
        tm.gmtoff as i64
    };
    #[cfg(windows)]
    let seconds = {
        #[repr(C)]
        #[derive(Default)]
        struct SystemTime {
            year: u16,
            month: u16,
            weekday: u16,
            day: u16,
            hour: u16,
            minute: u16,
            second: u16,
            millis: u16,
        }
        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn GetLocalTime(out: *mut SystemTime);
            fn GetSystemTime(out: *mut SystemTime);
        }
        let (mut local, mut utc) = (SystemTime::default(), SystemTime::default());
        // SAFETY: as duas estruturas têm o desenho da SYSTEMTIME e são graváveis.
        unsafe {
            GetLocalTime(&mut local);
            GetSystemTime(&mut utc);
        }
        let minutes = |t: &SystemTime| i64::from(t.hour) * 60 + i64::from(t.minute);
        let date = |t: &SystemTime| (t.year, t.month, t.day);
        let day = match date(&local).cmp(&date(&utc)) {
            std::cmp::Ordering::Greater => 1440,
            std::cmp::Ordering::Less => -1440,
            std::cmp::Ordering::Equal => 0,
        };
        (minutes(&local) - minutes(&utc) + day) * 60
    };
    #[cfg(not(any(unix, windows)))]
    let seconds = 0i64;
    (seconds as f64 / 3600.0).round() as i64
}

/// Bytes aleatórios do sistema: `/dev/urandom` no Unix, `BCryptGenRandom` no Windows.
pub fn random_bytes(buf: &mut [u8]) -> Res<()> {
    #[cfg(unix)]
    {
        std::io::Read::read_exact(&mut File::open("/dev/urandom")?, buf)?;
        Ok(())
    }
    #[cfg(windows)]
    {
        #[link(name = "bcrypt")]
        unsafe extern "system" {
            fn BCryptGenRandom(
                h_algorithm: *mut core::ffi::c_void,
                pb_buffer: *mut u8,
                cb_buffer: u32,
                dw_flags: u32,
            ) -> i32;
        }
        const BCRYPT_USE_SYSTEM_PREFERRED_RNG: u32 = 0x0000_0002;
        let len = u32::try_from(buf.len())?;
        // SAFETY: `buf` é um buffer gravável de `len` bytes e o algoritmo nulo com
        // `BCRYPT_USE_SYSTEM_PREFERRED_RNG` usa o gerador do sistema.
        let status = unsafe {
            BCryptGenRandom(
                std::ptr::null_mut(),
                buf.as_mut_ptr(),
                len,
                BCRYPT_USE_SYSTEM_PREFERRED_RNG,
            )
        };
        if status < 0 {
            return Err(format!("BCryptGenRandom falhou: 0x{:08x}", status as u32).into());
        }
        Ok(())
    }
}

/// O processo `pid` está vivo e tem `word` na linha de comando (ou no caminho do executável): o id
/// da tarefa ou `leme`, para um pid reaproveitado não valer.
pub fn process_alive(pid: u32, word: &str) -> bool {
    #[cfg(unix)]
    {
        std::fs::read(format!("/proc/{pid}/cmdline"))
            .is_ok_and(|c| !c.is_empty() && String::from_utf8_lossy(&c).contains(word))
    }
    #[cfg(windows)]
    {
        win_process_alive(pid, word)
    }
    #[cfg(not(any(unix, windows)))]
    {
        let _ = (pid, word);
        false
    }
}

#[cfg(windows)]
fn win_process_alive(pid: u32, word: &str) -> bool {
    use core::ffi::c_void;

    #[repr(C)]
    struct UnicodeString {
        length: u16,
        maximum_length: u16,
        buffer: *const u16,
    }

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn OpenProcess(access: u32, inherit: i32, pid: u32) -> *mut c_void;
        fn GetExitCodeProcess(process: *mut c_void, exit_code: *mut u32) -> i32;
        fn QueryFullProcessImageNameW(
            process: *mut c_void,
            flags: u32,
            exe_name: *mut u16,
            size: *mut u32,
        ) -> i32;
        fn CloseHandle(handle: *mut c_void) -> i32;
    }

    #[link(name = "ntdll")]
    unsafe extern "system" {
        fn NtQueryInformationProcess(
            process: *mut c_void,
            info_class: u32,
            info: *mut c_void,
            info_len: u32,
            return_len: *mut u32,
        ) -> i32;
    }

    const PROCESS_QUERY_LIMITED_INFORMATION: u32 = 0x1000;
    const STILL_ACTIVE: u32 = 259;
    const PROCESS_COMMAND_LINE_INFORMATION: u32 = 60;

    if pid == 0 {
        return false;
    }
    // SAFETY: chamadas Win32 documentadas com buffers válidos e fechamento do handle ao sair.
    unsafe {
        let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if handle.is_null() {
            return false;
        }
        let mut code: u32 = 0;
        let running = GetExitCodeProcess(handle, &mut code) != 0 && code == STILL_ACTIVE;
        let ok = if !running {
            false
        } else if word.is_empty() {
            true
        } else {
            let needle = word.to_lowercase();
            // Linha de comando completa (`ProcessCommandLineInformation` = 60, disponível desde o
            // Windows 8.1 com `PROCESS_QUERY_LIMITED_INFORMATION`): acha tanto o nome do executável
            // quanto o id da tarefa passado como argumento.
            let mut needed: u32 = 0;
            let _ = NtQueryInformationProcess(
                handle,
                PROCESS_COMMAND_LINE_INFORMATION,
                std::ptr::null_mut(),
                0,
                &mut needed,
            );
            let mut matched = None;
            let size = (needed as usize).max(4096);
            // Alinhamento de ponteiro para `UnicodeString`.
            let words = size.div_ceil(std::mem::size_of::<usize>());
            let mut buf = vec![0usize; words];
            let mut out_len: u32 = 0;
            let status = NtQueryInformationProcess(
                handle,
                PROCESS_COMMAND_LINE_INFORMATION,
                buf.as_mut_ptr().cast(),
                (buf.len() * std::mem::size_of::<usize>()) as u32,
                &mut out_len,
            );
            if status >= 0 && out_len as usize >= std::mem::size_of::<UnicodeString>() {
                let us = &*(buf.as_ptr().cast::<UnicodeString>());
                if !us.buffer.is_null() && us.length > 0 {
                    let slice = std::slice::from_raw_parts(us.buffer, (us.length / 2) as usize);
                    let cmdline = String::from_utf16_lossy(slice);
                    matched = Some(cmdline.to_lowercase().contains(&needle));
                }
            }
            matched.unwrap_or_else(|| {
                let mut name = vec![0u16; 1024];
                let mut len = name.len() as u32;
                if QueryFullProcessImageNameW(handle, 0, name.as_mut_ptr(), &mut len) != 0 {
                    let image = String::from_utf16_lossy(&name[..len as usize]);
                    image.to_lowercase().contains(&needle)
                } else {
                    false
                }
            })
        };
        CloseHandle(handle);
        ok
    }
}

/// O comando de um hook (`leme portao <regra>`, `leme contrato cobrar <tarefa>`): aspas simples no Unix, aspas duplas no
/// Windows (onde `cmd.exe` não trata aspas simples como delimitador).
pub fn hook_command(exe: &Path, what: &str, file: &Path) -> String {
    #[cfg(windows)]
    {
        format!("\"{}\" {what} \"{}\"", exe.display(), file.display())
    }
    #[cfg(not(windows))]
    {
        let q = |p: &Path| format!("'{}'", p.to_string_lossy().replace('\'', r"'\''"));
        format!("{} {what} {}", q(exe), q(file))
    }
}

/// Nome de arquivo seguro no NTFS e no POSIX: troca `:` (e outros caracteres proibidos no Windows)
/// por `_`, mantendo o id lógico intacto no JSON, no SQLite e no protocolo.
pub fn safe_file_name(id: &str) -> String {
    id.chars()
        .map(|c| match c {
            ':' | '<' | '>' | '"' | '/' | '\\' | '|' | '?' | '*' => '_',
            c => c,
        })
        .collect()
}

/// Monta o `Command` de um programa externo (`claude`, `gh`, `git`, ou um caminho de `LEME_CLAUDE` /
/// `LEME_GH`). No Windows, resolve pelo `PATH` + `PATHEXT` (para achar `claude.cmd` do npm, além de
/// `.exe`), e executa wrappers internos `@rem leme-exec:` direto no executável sem passar pelo
/// `cmd.exe` (preservando argumentos com quebras de linha e JSON com aspas).
pub fn program(prog: &str) -> Command {
    #[cfg(windows)]
    {
        let resolved = resolve_windows(prog);
        let mut cmd = if is_batch(&resolved)
            && let Some(argv) = read_leme_exec(&resolved)
        {
            let mut c = Command::new(&argv[0]);
            c.args(&argv[1..]);
            c
        } else {
            Command::new(resolved)
        };
        no_window(&mut cmd);
        cmd
    }
    #[cfg(not(windows))]
    {
        Command::new(prog)
    }
}

/// Escreve um wrapper executável mínimo para o demo ou testes (`<stem>.sh` no Unix, `<stem>.cmd` no
/// Windows) que delega para `exe` com `args` seguidos dos argumentos recebidos.
pub fn write_wrapper(dir: &Path, stem: &str, exe: &Path, args: &[&str]) -> io::Result<PathBuf> {
    #[cfg(windows)]
    {
        let path = dir.join(format!("{stem}.cmd"));
        let mut argv = Vec::with_capacity(1 + args.len());
        argv.push(exe.to_string_lossy().into_owned());
        argv.extend(args.iter().map(|s| (*s).to_string()));
        let meta = serde_json::to_string(&argv).map_err(io::Error::other)?;
        let line: Vec<String> = argv
            .iter()
            .map(|a| format!("\"{}\"", a.replace('"', "\"\"")))
            .collect();
        std::fs::write(
            &path,
            format!("@rem leme-exec:{meta}\r\n@{} %*\r\n", line.join(" ")),
        )?;
        set_executable(&path)?;
        Ok(path)
    }
    #[cfg(not(windows))]
    {
        let path = dir.join(format!("{stem}.sh"));
        let q = |s: &str| format!("'{}'", s.replace('\'', r"'\''"));
        let mut parts = vec![q(&exe.to_string_lossy())];
        parts.extend(args.iter().map(|a| q(a)));
        std::fs::write(
            &path,
            format!("#!/bin/sh\nexec {} \"$@\"\n", parts.join(" ")),
        )?;
        set_executable(&path)?;
        Ok(path)
    }
}

#[cfg(windows)]
fn is_batch(p: &Path) -> bool {
    p.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("cmd") || e.eq_ignore_ascii_case("bat"))
}

#[cfg(windows)]
fn read_leme_exec(p: &Path) -> Option<Vec<String>> {
    let text = std::fs::read_to_string(p).ok()?;
    let first = text.lines().next()?.strip_prefix("@rem leme-exec:")?;
    let argv: Vec<String> = serde_json::from_str(first.trim()).ok()?;
    (!argv.is_empty()).then_some(argv)
}

#[cfg(windows)]
fn resolve_windows(prog: &str) -> PathBuf {
    let p = Path::new(prog);
    let pathext = std::env::var("PATHEXT").unwrap_or_else(|_| ".COM;.EXE;.BAT;.CMD".into());
    let exts: Vec<&str> = pathext
        .split(';')
        .map(str::trim)
        .filter(|e| !e.is_empty())
        .collect();
    let probe = |base: &Path| -> Option<PathBuf> {
        if base.is_file() {
            return Some(base.to_path_buf());
        }
        if base.extension().is_none() {
            for ext in &exts {
                let mut os = base.as_os_str().to_os_string();
                os.push(ext);
                let cand = PathBuf::from(os);
                if cand.is_file() {
                    return Some(cand);
                }
            }
        }
        None
    };
    if prog.contains(['/', '\\']) || p.is_absolute() {
        return probe(p).unwrap_or_else(|| p.to_path_buf());
    }
    if let Some(paths) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&paths) {
            if let Some(found) = probe(&dir.join(prog)) {
                return found;
            }
        }
    }
    p.to_path_buf()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// O turno e a ação aprovada ao lado dele gravam o mesmo arquivo juntos: nenhum dos dois falha, quem
    /// lê no meio sempre acha um arquivo inteiro, e não sobra nada ao lado.
    #[test]
    fn two_threads_replace_the_same_file() {
        let dir = std::env::temp_dir().join(format!("leme-juntos-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("lista.json");
        std::thread::scope(|s| {
            for _ in 0..4 {
                s.spawn(|| {
                    for _ in 0..200 {
                        replace(&path, "[\"inteira\"]", false).unwrap();
                        assert_eq!(read(&path).unwrap(), "[\"inteira\"]");
                    }
                });
            }
        });
        assert_eq!(
            std::fs::read_dir(&dir).unwrap().count(),
            1,
            "sobrou arquivo ao lado"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// O fuso é o da máquina: num processo com `TZ` cinco horas atrás de UTC, -5.
    #[cfg(unix)]
    #[test]
    fn the_time_zone_is_the_machines() {
        if std::env::var_os("LEME_TZ_PROBE").is_some() {
            assert_eq!(tz_hours(), -5);
            return;
        }
        let out = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "platform::tests::the_time_zone_is_the_machines"])
            .env("TZ", "XXX5")
            .env("LEME_TZ_PROBE", "1")
            .output()
            .unwrap();
        let said = String::from_utf8_lossy(&out.stdout);
        assert!(out.status.success() && said.contains("1 passed"), "{said}");
    }

    #[test]
    fn random_bytes_produces_non_zero_output() {
        let mut a = [0u8; 32];
        let mut b = [0u8; 32];
        random_bytes(&mut a).unwrap();
        random_bytes(&mut b).unwrap();
        assert_ne!(a, [0u8; 32]);
        assert_ne!(a, b);
    }

    #[test]
    fn safe_file_name_replaces_colons_and_slashes() {
        assert_eq!(safe_file_name("pesquisa:mj9x2k1f"), "pesquisa_mj9x2k1f");
        assert_eq!(safe_file_name("agenda:abc123"), "agenda_abc123");
        assert_eq!(safe_file_name("trabalho:w01"), "trabalho_w01");
        assert_eq!(safe_file_name("a/b\\c:d*e?f"), "a_b_c_d_e_f");
    }

    #[test]
    fn process_alive_checks_pid_and_command_line() {
        let me = std::process::id();
        assert!(process_alive(me, ""));
        assert!(process_alive(me, "leme"));
        assert!(!process_alive(me, "pesquisa:nao-esta-na-linha-de-comando"));
        assert!(!process_alive(u32::MAX, ""));
    }

    #[cfg(windows)]
    #[test]
    fn program_runs_cmd_with_spaces_and_json_args() {
        let dir = std::env::temp_dir().join(format!("leme-cmd-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let script = dir.join("echo-args.cmd");
        std::fs::write(&script, "@echo off\r\necho %1\r\necho %2\r\n").unwrap();
        let json_arg = r#"{"permissions":{"deny":["Read(**/.env*)"]}}"#;
        let out = program(script.to_str().unwrap())
            .args(["com espaco", json_arg])
            .output()
            .unwrap();
        assert!(out.status.success(), "{out:?}");
        let stdout = String::from_utf8_lossy(&out.stdout);
        assert!(stdout.contains("com espaco"), "{stdout}");
        assert!(stdout.contains("permissions"), "{stdout}");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
