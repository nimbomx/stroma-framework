// Construye las islas de esta carpeta. Cada archivo que empieza con mayúscula es una isla: `Contador.jsx` es la isla `Contador`.
// Los demás, como `carrito.js`, son para compartir entre ellas.
// `stroma.islas` en package.json dice con qué biblioteca van los `.jsx`. La otra se pide en el nombre: `Tabla.solid.jsx` o `Tabla.preact.jsx`.
import { readdirSync, readFileSync } from 'node:fs'
import { join } from 'node:path'
import { gzipSync } from 'node:zlib'
import { defineConfig } from 'vite'

const here = import.meta.dirname
const { stroma, dependencies = {} } = JSON.parse(readFileSync(join(here, 'package.json'), 'utf8'))
const usual = stroma?.islas

// How each library opens a component. All that Stroma asks for is a file that exports `mount(el, data)` and gives back how to close it.
const LIBRARIES = {
  preact: {
    needs: 'preact',
    mount: "import { h, render } from 'preact'; export default (el, data) => { render(h(C, data), el); return () => render(null, el) }",
    config: async () => ({
      oxc: { jsx: { runtime: 'automatic', importSource: 'preact' } },
      // What was written for React runs on Preact.
      resolve: { alias: { 'react/jsx-runtime': 'preact/jsx-runtime', 'react-dom/client': 'preact/compat/client', 'react-dom': 'preact/compat', react: 'preact/compat' } },
    }),
  },
  solid: {
    needs: 'solid-js',
    mount: "import { createComponent, render } from '@solidjs/web'; export default (el, data) => render(() => createComponent(C, data), el)",
    config: async () => {
      const { default: solid } = await import('@solidjs/vite-plugin')
      return { plugins: [solid(usual === 'solid' ? { exclude: /\.preact\.[jt]sx$/ } : { include: /\.solid\.[jt]sx$/ })] }
    },
  },
}
if (!LIBRARIES[usual]) throw new Error('Di en islas/package.json con qué van los .jsx: "stroma": { "islas": "preact" }')

const PARTS = /^(\p{Lu}[^.]*)(?:\.(preact|solid))?\.[jt]s(x?)$/u
const files = readdirSync(here).filter((f) => PARTS.test(f))
const names = files.map((f) => PARTS.exec(f)[1])
const twice = names.find((n, i) => names.indexOf(n) !== i)
if (twice) throw new Error(`Hay dos islas que se llaman ${twice}`)

const islands = {
  name: 'stroma-islands',
  resolveId: (id) => (id.startsWith('island:') ? `\0${id}` : null),
  load(id) {
    if (!id.startsWith('\0island:')) return null
    const file = id.slice('\0island:'.length, -'.js'.length)
    const from = JSON.stringify(join(here, file))
    const [, , library = usual, component] = PARTS.exec(file)
    // A `.js` or a `.ts` has no component: it exports its own `mount`.
    if (!component) return `export { default } from ${from}`
    if (!dependencies[LIBRARIES[library].needs]) throw new Error(`${file} necesita \`stroma add ${library}\``)
    return `import C from ${from}; ${LIBRARIES[library].mount}`
  },
  generateBundle: {
    order: 'post',
    handler(_, bundle) {
      for (const f of Object.values(bundle)) {
        if (/\.(js|css)$/.test(f.fileName)) this.emitFile({ type: 'asset', fileName: `${f.fileName}.gz`, source: gzipSync(f.code ?? f.source, { level: 9 }) })
      }
    },
  },
}

const parts = await Promise.all(Object.values(LIBRARIES).filter((l) => dependencies[l.needs]).map((l) => l.config()))
const { plugins = [], ...rest } = Object.assign({}, ...parts)
export default defineConfig({
  root: here,
  publicDir: false,
  plugins: [islands, ...plugins],
  ...rest,
  build: {
    outDir: 'dist',
    manifest: 'manifest.json',
    modulePreload: false,
    assetsInlineLimit: 0,
    rolldownOptions: {
      input: Object.fromEntries(files.map((f, i) => [names[i], `island:${f}.js`])),
      preserveEntrySignatures: 'strict',
      output: { entryFileNames: '[name]-[hash].js', chunkFileNames: 'parte-[hash].js', assetFileNames: '[name]-[hash][extname]' },
    },
  },
})
