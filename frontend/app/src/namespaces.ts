// Which plugins' messages the page uses, and in which language they are loaded.

export interface MessageSource {
  /** Loads the messages of `plugin` in `locale`. */
  load(plugin: string, locale: string): Promise<void>;
  /** The language shown. */
  shown(): string;
  /** Shows `locale`, once its messages are there. */
  show(locale: string): Promise<void>;
}

export class Namespaces {
  readonly #source: MessageSource;
  /** Each plugin used, with its first messages on their way. */
  readonly #plugins = new Map<string, Promise<unknown>>();
  /** The language shown, or being changed to. */
  #target: string | null = null;

  constructor(source: MessageSource) {
    this.#source = source;
  }

  /**
   * Loads the messages of plugins the page starts to show; known ones are not loaded again, but
   * waited for. While the language changes they are loaded in both, since the change loads only
   * those it knew of.
   */
  async add(plugins: readonly string[]): Promise<void> {
    const shown = this.#source.shown();
    const locales = [...new Set([shown, this.#target ?? shown])];
    const wanted = [...new Set(plugins)];
    for (const plugin of wanted) {
      if (this.#plugins.has(plugin)) continue;
      this.#plugins.set(plugin, Promise.all(locales.map((locale) => this.#source.load(plugin, locale))));
    }
    await Promise.all(wanted.map((plugin) => this.#plugins.get(plugin)));
  }

  /** Shows `locale` with the messages of every plugin used and of `others`. */
  async change(locale: string, others: readonly string[]): Promise<void> {
    this.#target = locale;
    await Promise.all([...others, ...this.#plugins.keys()].map((plugin) => this.#source.load(plugin, locale)));
    // Another change began meanwhile: that one shows its language.
    if (this.#target === locale) await this.#source.show(locale);
  }
}
