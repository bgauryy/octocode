import { defineConfig } from 'vitest/config';

export default defineConfig({
  cacheDir: '../../../node_modules/.vite',
  test: {
    root: import.meta.dirname,
    include: ['tests/**/*.test.ts'],
    // Registers the pack before a test's own imports load core's registries.
    setupFiles: ['./index.ts'],
  },
});
