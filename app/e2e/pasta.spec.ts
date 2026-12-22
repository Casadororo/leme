// A limpeza das pastas de demo. No Windows, uma pasta que é a de trabalho de um processo não se apaga
// (EBUSY); no Linux apaga, então só o job do Windows põe este caso à prova.
import { expect, test } from '@playwright/test'
import { spawn } from 'node:child_process'
import { once } from 'node:events'
import fs from 'node:fs'
import os from 'node:os'
import path from 'node:path'
import { removeDir } from './app'

test('apagar a pasta de um teste espera o processo que ainda a segura sair', async () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'leme-presa-'))
  const inside = path.join(dir, 'cerebro')
  fs.mkdirSync(inside)
  const holder = spawn(process.execPath, ['-e', "process.stdout.write('ok'); setTimeout(() => {}, 1000)"], { cwd: inside, stdio: ['ignore', 'pipe', 'inherit'] })
  await once(holder.stdout, 'data')
  await removeDir(dir)
  expect(fs.existsSync(dir)).toBe(false)
})
