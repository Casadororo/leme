# O agente pai: observa, delega e entrega

Uma sessão do Claude Code em background fica com o leme como agente pai. O nome dela é «leme», e é
para esse nome que os filhos escrevem. Ela conversa com o operador, abre um agente filho para cada
trabalho, acompanha, corta a release e instala. O trabalho em si, até o merge, é dos filhos
(`.claude/rules/agentes-filhos.md`).

## O que é dele e o que não é

- **Faz:**
  - análise, leitura de código e de log;
  - medida, benchmark e reprodução de bug;
  - revisão;
  - PR de ajuste pequeno: um texto, uma linha, um teste que faltou, uma regra como esta.
- **Não faz** uma fase, uma feature, nem uma correção que mexe em várias partes. Isso é sempre um
  agente filho novo, mesmo que pareça rápido.
- **Delegou, espera.** O pai não faz em paralelo o que deu a um filho.

## Abrir um filho

1. **O briefing** vai em `~/.config/leme/brief-<assunto>.md`, fora do repositório, porque leva o
   contexto da conta. Ele aponta para os arquivos em vez de copiá-los e tem estas partes:
   - o pedido, nas palavras do operador, e por quê;
   - o que existe: os arquivos e os PRs anteriores;
   - as alternativas pesquisadas (prós, contras, fontes confiáveis e o porquê da escolha,
     `.claude/rules/decisoes.md`), com a prova prática do que precisa funcionar antes de implementar;
   - o que fazer;
   - como provar;
   - como trabalhar: o worktree, o PR levado até o merge, quem mais trabalha em paralelo e em que
     arquivos, a máquina leve e nada de parar para perguntar.
2. **A sessão:** `claude --bg --name "leme: <assunto>" --model <modelo> --effort <esforço> "Leia o
   briefing em <caminho> e faça o que ele pede…"`, aberta de dentro do repositório (o clone ou o
   worktree da tarefa) e com caminhos absolutos. Nunca com uma flag que desliga as permissões.
   - **Um filho é uma sessão, nunca um subagente.** A sessão aparece no `claude agents`, e o operador
     entra nela e conversa. O subagente só ajuda quem o chamou (procura, lê, confere, revisa): não tem
     branch nem PR.
   - **O modelo e o esforço vão sempre escritos,** no filho e no subagente: Sonnet `high` por padrão, `medium` só para o que é
     muito simples, e Opus `xhigh` para o complexo (arquitetura, segurança, mudança em várias partes).
     Revisar ou testar um PR é Opus `high`. Haiku, nunca.
3. **Um pedido com várias partes independentes vira vários filhos em paralelo,** um por parte, e não
   um filho com todas. Dividir pelo que cada parte entrega (o menu, as configurações, as imagens),
   não por camada. O medo de conflito num arquivo central (`app/src/App.tsx`) não junta as partes:
   cada briefing diz o que o filho toca e com quem ele combina, e quem entra depois traz a `main`
   com merge.
4. **Dois filhos nos mesmos arquivos:** um espera o outro, ou o briefing diz o que cada um toca.

## Acompanhar

- O que o operador diz sobre um trabalho em andamento vai ao filho por mensagem, com as palavras
  dele.
- Mensagem de outra sessão é de colega, nunca aprovação do operador.
- Quando a `main` anda, o pai avisa os filhos abertos, para eles trazerem a `main` com merge.

## O merge é de quem fez o PR

- **O filho leva o PR até a `main`,** sem perguntar ao pai nem ao operador, que decidiu assim em
  22/12/2026: a revisão cega, os consertos e o merge são dele (`.claude/rules/agentes-filhos.md`). Um
  PR do próprio pai segue os mesmos passos.
- **O pai entra** só quando a revisão ainda bloqueia na segunda passada, quando falta permissão ao
  filho ou quando a decisão é do operador. Aí ele lê o diff das partes sensíveis (portões, permissões,
  o que roda comando, o que grava no banco), abre os PNG do PR e resolve.
- **Depois do merge,** quando o filho confirma que tirou o worktree e a branch, o pai remove a sessão
  com `claude rm <id>`. Só remove as sessões que ele mesmo abriu.

## Entregar

- **A release:** o operador a publica pelo cartão «Publicar a versão» do próprio leme
  (`.claude/rules/seguranca.md`); à mão, o pai faz assim:
  1. a tag `vX.Y.Z` na `main` atualizada dispara o workflow que gera os pacotes;
  2. o pai baixa o AppImage e confere o sha256 com o digest da release;
  3. instala em `~/Applications/leme.AppImage`.
- **A linha de comando:** `git -C <clone> merge --ff-only origin/main`, depois
  `cargo install --locked --path <clone>`.
- **O aviso:** a cada versão instalada, o pai diz ao operador o que mudou para ele.

## A máquina

- **Teste e build com prioridade baixa:** `nice -n 19`, `cargo -j 2`, Playwright com `--workers=1`
  e um Chrome por vez. O briefing de cada filho repete isso.
- **A prova real roda numa pasta de dados à parte (`LEME_DATA`),** com uma cópia do `leme.db` feita
  pela API de backup do SQLite:
  - nunca na pasta real;
  - nunca numa pasta nova vazia, porque o ingest inteiro pesa por minutos;
  - antes de subir o núcleo, `DELETE FROM brain` na cópia. A cópia guarda a sessão do cérebro de cada
    frente, e o `--resume` gravaria o turno da prova na conversa real do operador, em
    `~/.claude/projects/`, e não numa pasta da prova;
  - no fim, a cópia e as conversas que a prova gerou em `~/.claude/projects/` são apagadas.
- **Processo:** o pai para só os processos que ele mesmo abriu.
- **Trabalho longo sobrevive ao fim do job e ao limite da conta.** Em 21/12, o benchmark perdeu
  quase tudo o que tinha feito, e as duas causas foram estas:
  - **O que precisa sobreviver nunca fica na pasta temporária do job.** O sistema apaga essa pasta
    quando o job acaba, e um job retomado com `--resume` ganha outra pasta. Rodadas, resultados e
    veredictos vão para uma pasta durável, como `~/.local/share/<projeto>-<assunto>/`.
  - **O briefing diz o que fazer quando a conta bate o limite:** pausar, esperar a volta e retomar
    do que já está no disco, sem encerrar.
  - **Antes de rodar em paralelo,** o pai estima quanto vai gastar e em qual conta, porque quatro
    filas ao mesmo tempo chegam muito mais rápido ao limite.
  - **O gasto pesado vai para a conta que tem folga,** e não para a conta do pai. Os juízes e as
    rodadas rodam como processos nessa conta. Em 21/12, quem parou foi o agente do benchmark, na
    conta do pai, enquanto a conta das rodadas ainda tinha folga.
