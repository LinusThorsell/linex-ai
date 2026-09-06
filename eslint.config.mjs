import eslint from '@eslint/js';
import eslintPluginSvelte from 'eslint-plugin-svelte';
import globals from 'globals';
import tseslint from 'typescript-eslint';

export default [
  {
    ignores: [
      '**/.cache/**',
      '**/.svelte-kit/**',
      '**/build/**',
      '**/coverage/**',
      '**/node_modules/**',
      '**/target/**',
    ],
  },
  eslint.configs.recommended,
  ...tseslint.configs.recommended,
  ...eslintPluginSvelte.configs.recommended,
  {
    files: ['manager-ui/src/lib/api/generated/**/*.ts'],
    rules: {
      '@typescript-eslint/no-explicit-any': 'off',
    },
  },
  {
    // The registry Button is a generic anchor/button primitive. Application
    // callers remain responsible for passing resolve(...) for internal routes.
    files: ['manager-ui/src/lib/components/ui/button/button.svelte'],
    rules: {
      'svelte/no-navigation-without-resolve': 'off',
    },
  },
  {
    files: ['manager-ui/src/**/*.{js,ts,svelte}'],
    ignores: [
      'manager-ui/src/**/*.server.{js,ts}',
      'manager-ui/src/**/+server.{js,ts}',
      'manager-ui/src/lib/server/**/*.{js,ts}',
    ],
    languageOptions: {
      globals: globals.browser,
    },
  },
  {
    files: [
      '*.config.{js,mjs,cjs,ts}',
      'manager-ui/*.config.{js,mjs,cjs,ts}',
      'manager-ui/src/**/*.server.{js,ts}',
      'manager-ui/src/**/+server.{js,ts}',
      'manager-ui/src/lib/server/**/*.{js,ts}',
      'deploy/**/*.mjs',
      'tests/**/*.mjs',
      'tooling/**/*.mjs',
    ],
    languageOptions: {
      globals: globals.node,
    },
  },
  {
    files: ['**/*.svelte'],
    languageOptions: {
      parserOptions: {
        parser: tseslint.parser,
      },
    },
  },
];
