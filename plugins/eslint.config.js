import tseslint from 'typescript-eslint'

export default tseslint.config(
  { ignores: ['**/dist', '**/node_modules', 'discovery', 'esphome', 'resideo', 'tapo', 'sdk-python'] },
  ...tseslint.configs.recommended,
)
