// Opens each island when its moment comes. It knows nothing of the library that the island uses, only that its file exports `mount(el, data)`.
customElements.define('stroma-island', class extends HTMLElement {
  connectedCallback() {
    if (this.dataset.when === 'visible') {
      this.watch = new IntersectionObserver((seen) => seen.some((e) => e.isIntersecting) && this.open(), { rootMargin: '200px' })
      this.watch.observe(this)
    } else if (this.dataset.when === 'idle' && window.requestIdleCallback) requestIdleCallback(() => this.open(), { timeout: 2000 })
    else this.open()
  }
  disconnectedCallback() {
    this.watch?.disconnect()
    this.close?.()
    this.close = null
  }
  async open() {
    this.watch?.disconnect()
    // If the file does not arrive, what the server drew stays...
    const { default: mount } = await import(this.dataset.src)
    if (!this.isConnected || this.close) return
    this.replaceChildren()
    const end = mount(this, JSON.parse(this.dataset.data))
    this.close = typeof end === 'function' ? end : () => {}
    this.dataset.open = ''
  }
})
