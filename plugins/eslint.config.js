import tseslint from 'typescript-eslint'

export default tseslint.config(
  { ignores: ['**/dist', '**/node_modules', 'discovery', 'esphome', 'resideo', 'tapo', 'sdk-python'] },
  ...tseslint.configs.recommended,
  {
    files: ['*/src/**/*.ts'],
    ignores: ['sdk-node/**'],
    rules: {
      'no-restricted-imports': ['error', 'mqtt', 'mqttjs'],
      'no-restricted-globals': ['error', 'setInterval'],
    },
  },
)
