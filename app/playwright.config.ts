import { defineConfig } from '@playwright/test'

// O app de verdade, headless, um de cada vez (cada teste sobe o Electron e o núcleo do demo).
export default defineConfig({
  testDir: 'e2e',
  workers: 1,
  timeout: 60_000,
  expect: { timeout: 15_000 },
  reporter: [['list']],
})
