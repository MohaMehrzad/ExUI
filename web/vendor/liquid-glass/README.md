# Liquid Glass UI 4.0.5

The eleven TypeScript files here are the original renderer, surface presets, backdrop
reader, moving lens and switch optics from the [One More Think registry](https://liquidglass.onemorethink.dev/r/liquid-glass.json).
The registry response used for this import has SHA-256
`41ca80c4328c1fb0b172345a60c711cd2303647b260cd9a51918f7b9f4f15173`.
Each file matches the corresponding entry's `content` byte for byte.
The [notices](../../public/licenses/liquid-glass.txt) ship in the app.

Run `pnpm glass` in `web` to compile the kit with its own strict TypeScript
project. Development, builds, typechecks and tests do this automatically.
The generated JS and declarations stay in `dist/`. ExUI's application code
keeps its additional unchecked-index diagnostics. No remote assets or CDN
scripts are loaded at runtime.

Keep application behavior in `components/glass.tsx` and `components/control/kit.tsx`.
The switch scene in `components/switch-glass.tsx` adapts the kit's
`controls/Switch.tsx` to a bounded canvas and a controlled Radix switch.
When updating, review
both DOM painters and the lens gesture handling, then run the glass browser
tests against the new embedded UI. The renderer must only sample the
decorative backdrop and the moving lens must only see fixed labels.
