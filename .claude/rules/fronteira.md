# Fronteira: o que nunca entra no repositório

O código do leme é genérico. Quem usa traz o que é da sua organização pela configuração local, e
os dados nunca saem da máquina.

## Nada da organização

- **Fica fora:** nome de empresa, de cliente, de produto interno, de repositório, de board, de
  canal; URLs internas; nomes de tabela, de engine, de pasta de um projeto real; nomes de pessoas.
- **Vai em `~/.config/leme/`:** `config.toml` (a conta e o modelo), `entities.toml` (os padrões de
  entidade da org: tabelas, engines, URLs de board, card, chamado e chat), `repos.toml` (repositório
  → pasta), `links.toml` (ligações entre frentes), `cards.toml` (o conector de cards) e `travas.toml` (o
  comando de deploy e as branches protegidas).
- **No código, só o que vale para qualquer um:** URL de PR e de issue do GitHub, nome de branch,
  caminho de arquivo, SHA de commit. Um padrão da org entra como exemplo genérico nos testes
  (`acme/loja`, `tabela_pedidos`), nunca o real.
- **O teste `fronteira`** lê `~/.config/leme/proibidos.txt` (um termo por linha), se existir, e falha
  se algum termo aparecer em arquivo versionado. No CI o arquivo não existe e o teste passa; na sua
  máquina ele pega o vazamento antes do push.

## Nenhum dado

- O log, o banco, os cartões das frentes e os retratos de PR ficam em `~/.local/share/leme/`
  (permissão 0700) e nunca entram no repositório, nem como fixture.
- Fixture é sintética: transcript, prompt e mensagem inventados, no formato real.
- Segredo colado em prompt ou transcript é redigido antes de gravar (`ghp_`, `github_pat_`,
  `sk-`, `AIza`, `xox?-`, `AKIA`, JWT, chave privada em PEM, `token`/`senha`/`password`/`secret` com
  `=`, `:` ou `--`, `Authorization`, credencial em URL), com teste. Em prosa («token: expirado») o
  valor só é redigido quando tem cara de segredo, para não abrir buraco no texto.
