import { expect, test } from '@playwright/test'
import { launch } from './app'

/** O id de teste da sessão n do demo como tarefa do painel. */
const session = (n: number) => `tarefa-sessao:d0c0a00${n}-0000-4000-8000-00000000000${n}`

test('o painel: as sessões do Claude Code como tarefas nos estados do desenho, o cabeçalho e o detalhe com um clique', async () => {
  const { page, close } = await launch()
  try {
    const panel = page.getByTestId('trabalho')
    // O cabeçalho conta só o que está rodando ou pede atenção; o que pede o operador vem primeiro.
    await expect(panel.getByTestId('trabalho-conta')).toHaveText('2 rodando · 1 atenção')
    await expect(panel.locator('.task .state')).toHaveText(['atenção', 'rodando', 'rodando', 'esperando', 'falhou', 'feito', 'cancelado', 'inativo'])

    // Um clique mostra o nome, a pasta, o tempo e a última mensagem; outro fecha.
    const blocked = panel.getByTestId(session(1))
    await expect(blocked.locator('.title')).toHaveText('dedup da importação em lote')
    await expect(blocked.locator('.where')).toHaveText('loja · há 25 min')
    await expect(blocked.locator('.detail')).toHaveCount(0)
    await blocked.getByRole('button').click()
    await expect(blocked.locator('.detail p').first()).toHaveText('pasta /src/loja')
    await expect(blocked.locator('.detail')).toContainText('em background · blocked · idle · d0c0a001')
    await expect(blocked.locator('blockquote')).toHaveText(/^Achei duas causas para a duplicação/)
    await blocked.getByRole('button').click()
    await expect(blocked.locator('.detail')).toHaveCount(0)

    // A sessão que mudou de pasta (um worktree) também traz a última mensagem.
    const running = panel.getByTestId(session(2))
    await running.getByRole('button').click()
    await expect(running.locator('blockquote')).toHaveText(/^Rodando os testes da importação em lote/)

    // O /agentes mostra a mesma lista na conversa, como na TUI.
    const box = page.getByLabel('mensagem')
    await box.fill('/agentes')
    await box.press('Enter')
    await expect(page.locator('.note.dim').filter({ hasText: 'sessões do Claude Code · 2 rodando · 1 atenção' })).toBeVisible()
    await expect(page.locator('.note').filter({ hasText: /^atenção · dedup da importação em lote · loja · há 25 min · d0c0a001$/ })).toBeVisible()

    // Recarregada, a interface recebe do núcleo a última lista, sem esperar a próxima leitura.
    await page.reload()
    await expect(page.getByTestId('trabalho-conta')).toHaveText('2 rodando · 1 atenção')
    await expect(page.locator('.task')).toHaveCount(8)
  } finally {
    await close()
  }
})
