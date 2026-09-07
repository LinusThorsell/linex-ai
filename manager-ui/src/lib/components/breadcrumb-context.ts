import { createContext } from 'svelte';
import { SvelteMap } from 'svelte/reactivity';

export class BreadcrumbLabelState {
  readonly #labels = new SvelteMap<string, string>();

  set(pathname: string, label: string) {
    this.#labels.clear();
    this.#labels.set(pathname, label);
  }

  get(pathname: string): string | undefined {
    return this.#labels.get(pathname);
  }
}

export const [getBreadcrumbLabelState, setBreadcrumbLabelState] =
  createContext<BreadcrumbLabelState>();
