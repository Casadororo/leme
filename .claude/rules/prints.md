# Telas: print, nunca ASCII

Para mostrar uma tela do leme, tire um print de verdade, em PNG. Nunca desenhe a tela em ASCII nem
cole o texto dela num bloco de código: nem no PR, nem no README, num comentário ou numa resposta.

## Como tirar

**Tela do app desktop:** o `npm --prefix app run pictures` sobe o app de verdade, headless, com
`leme serve --demo` e escala 2 (`--force-device-scale-factor=2`), e grava um PNG por tela na pasta de
`LEME_PICTURES`. Toda tela nova ganha um caso nele, nunca um desenho (`.claude/rules/app.md`).
Depois, o passo 3 abaixo.

**Tela de terminal** (a REPL, enquanto existir):

1. **A tela em SVG, gerada por teste.** Toda tela do leme ganha um caso de teste ignorado que a
   desenha com dados sintéticos e grava o SVG na pasta de `LEME_PICTURES`:
   `LEME_PICTURES=<pasta> cargo test --manifest-path <wt>/Cargo.toml pictures -- --ignored`.
   Uma tela que nenhum caso faz ganha um caso, nunca um desenho.
2. **Do SVG para o PNG, na escala 2**, com o Chrome headless, na largura e na altura do `<svg>`:

   ```sh
   google-chrome --headless --disable-gpu --hide-scrollbars --user-data-dir=<pasta temporária> \
     --force-device-scale-factor=2 --window-size=<largura>,<altura> \
     --screenshot=<arquivo>.png file://<arquivo>.svg
   ```

3. **Olhe o PNG antes de usar**: abra a imagem e confira que ela mostra o que o texto diz.

## Onde vai

- **README e docs:** o PNG fica em `docs/`. Se o PR muda uma tela que eles mostram, o print é
  refeito no mesmo PR.
- **PR:** o PNG vai em `docs/` no próprio PR, e o corpo o mostra pelo link do commit, que não muda
  depois do merge: `https://github.com/<dono>/leme/blob/<sha>/docs/<arquivo>.png?raw=true`. Uma
  mudança de tela mostra o antes e o depois.
