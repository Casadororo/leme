# Decisões: pesquisa, alternativas e prova antes de implementar

Nenhuma escolha relevante — biblioteca, arquitetura, protocolo, engine ou fluxo novo — sai só da
cabeça do agente. Antes de decidir e antes de escrever código em cima da escolha, pesquise na web,
compare opções reais e prove o que precisa funcionar.

## Antes de escolher

1. **Pesquise o estado da arte e referências reais.** Consulte documentação oficial atual e veja o
   que projetos abertos e ferramentas de referência do mesmo domínio usam na prática.
2. **Levante alternativas concretas (não uma só).** Compare pelo menos 2–3 opções viáveis para o
   problema, trazendo **prós, contras e trade-offs** de cada uma, com foco nos critérios do leme:
   - funciona em **Windows e Linux**;
   - é **relativamente leve** (build, tamanho, memória e latência — `.claude/rules/app.md`);
   - é **comprovadamente bom**, mantido e de **fonte confiável**;
   - respeita `.claude/rules/dependencias.md` (poucas dependências, travadas, sem serviços externos
     desnecessários) e `.claude/rules/seguranca.md`.
3. **Teste antes de implementar.** Uma suposição sobre flag de CLI, API de sistema, permissão,
   empacotamento, áudio ou protocolo se valida num teste curto antes de construir a feature inteira
   em cima dela.
4. **Registre o embasamento.** A comparação (opções consideradas, prós e contras, fontes confiáveis
   e o motivo da escolha) vai no briefing do trabalho, no documento de desenho (`docs/`) quando for
   decisão estrutural e no corpo do PR.

## O que não precisa deste rito

Correções pequenas e óbvias (um bug isolado, um texto, um ajuste de estilo ou um teste que faltou)
seguem direto sem burocracia. Quando houver escolha de biblioteca, formato, protocolo, dependência
nova ou desenho de uma frente nova, esta regra vale sempre.
