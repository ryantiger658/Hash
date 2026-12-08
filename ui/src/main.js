import 'hack-font/build/web/hack.css'
import { initTheme } from './lib/theme.js'
import { mount } from 'svelte'
import App from './App.svelte'

// Apply stored theme before first render to prevent a flash of wrong colors.
initTheme()

// Svelte 5 replaced `new App(...)` with `mount(App, ...)`.
const app = mount(App, {
  target: document.getElementById('app'),
})

export default app
