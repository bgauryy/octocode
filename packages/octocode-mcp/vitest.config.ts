import { defineConfig } from 'vitest/config';

export default defineConfig({
  build: { sourcemap: false },
  server: { sourcemapIgnoreList: () => true },
  test: {
    environment: 'node',
    pool: 'threads',
    globals: true,
    include: ['tests/**/*.test.ts'],
    // Temp home, no credentials, dead proxy, guarded fetch and child processes.
    setupFiles: [
      '../../test-utils/external-effects-guard.ts',
      'tests/setup.ts',
    ],
    // The install and launcher tests start real child processes.
    testTimeout: 30000,
    hookTimeout: 15000,
    teardownTimeout: 1000,
    restoreMocks: true,
    clearMocks: true,
    coverage: {
      provider: 'v8',
      reporter: ['text', 'json', 'html'],
      include: ['src/**/*.ts'],
      exclude: ['src/**/*.test.ts', 'src/**/*.spec.ts'],
      thresholds: {
        statements: 78,
        branches: 64,
        functions: 80,
        lines: 80,
      },
    },
  },
});
