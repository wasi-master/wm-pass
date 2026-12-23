// The generator's settings and its current value.
//
// Passwords are drawn once at the longest length and shown as a prefix, so dragging the length adds
// and removes one character at a time instead of replacing them all. A prefix can miss a class the
// longer value had, so letting go checks for that and draws again if it did.

import { consumeText, pass } from '../engine/pass.svelte';
import { prefs } from '../engine/prefs.svelte';
import type { PresetView } from '../engine/types';

export const BUFFER = 128;

/** What each number may be. Android and the terminal offer the same. */
export const LIMITS = { length: [8, BUFFER], words: [3, 20], syllables: [2, 16], pin: [4, 20], dots: [4, 9] } as const;

export function within([min, max]: readonly [number, number], value: number): number {
  return Math.min(max, Math.max(min, value));
}

export class GenState {
  mode = $state<string>(prefs.v.gen_mode);
  length = $state(within(LIMITS.length, prefs.v.gen_length));
  lower = $state(true);
  upper = $state(true);
  digits = $state(true);
  symbols = $state<boolean>(prefs.v.gen_symbols);
  noAmbiguous = $state<boolean>(prefs.v.gen_no_ambiguous);
  words = $state(within(LIMITS.words, prefs.v.gen_words));
  separator = $state('-');
  capitalize = $state(false);
  includeDigit = $state(true);
  syllables = $state(6);
  pin = $state(6);
  dots = $state(6);
  pattern = $state('Cvcv-9999');

  /** Whether the site has rules of its own for passwords. Known once one has been made for it. */
  siteHasRules = $state(false);
  /** Off once you would rather choose the characters. */
  followSite = $state(true);
  /** Whether the password shown was made to the site's rules, so the choice of characters had no say in it. */
  fitted = $state(false);

  private buffer = $state('');
  private whole = $state('');
  private drawnBits = $state(0);
  /** Counts the draws, so an answer that comes back after a later one was asked for is dropped. */
  private draw = 0;

  value = $derived(this.mode === 'password' && !this.fitted ? this.buffer.slice(0, this.length) : this.whole);
  bits = $derived(this.mode === 'password' && !this.fitted ? (this.drawnBits * this.length) / BUFFER : this.drawnBits);

  /** `site` is the website the password is for, when it is made for one. */
  constructor(private readonly site = '') {}

  /** Set up for a login's password, which a lock pattern would make a poor one. */
  static forLogin(site = '') {
    const state = new GenState(site);
    if (state.mode === 'lock') state.mode = 'password';
    return state;
  }

  private recipe() {
    switch (this.mode) {
      case 'password':
        return { Password: { length: BUFFER, lower: this.lower, upper: this.upper, digits: this.digits, symbols: this.symbols, exclude_ambiguous: this.noAmbiguous } };
      case 'passphrase':
        return { Passphrase: { words: this.words, separator: this.separator, capitalize: this.capitalize, include_digit: this.includeDigit } };
      case 'pronounceable':
        return { Pronounceable: { syllables: this.syllables, separator: '' } };
      case 'pin':
        return { Pin: { length: this.pin } };
      case 'lock':
        return { LockPattern: { dots: this.dots } };
      default:
        return { Pattern: this.pattern };
    }
  }

  private prefixIsWhole(candidate: string) {
    const shown = candidate.slice(0, this.length);
    if (this.lower && !/\p{Ll}/u.test(shown)) return false;
    if (this.upper && !/\p{Lu}/u.test(shown)) return false;
    if (this.digits && !/\d/.test(shown)) return false;
    if (this.symbols && !/[^\p{L}\p{N}]/u.test(shown)) return false;
    return true;
  }

  /** A password to the site's rules, at the length chosen or the nearest the site takes. False when it has none. */
  private async rollForSite(draw: number): Promise<boolean> {
    const reply = await pass.engine('gen.for_site', { domain: this.site, length: this.length });
    const text = consumeText(reply.secret);
    if (draw !== this.draw) return true;
    this.siteHasRules = reply.json.site_rules === true;
    if (!this.siteHasRules) return false;
    this.drawnBits = Number(reply.json.bits) || 0;
    this.whole = text;
    this.fitted = true;
    return true;
  }

  async roll() {
    const draw = ++this.draw;
    if (this.mode === 'password' && this.followSite && this.site.trim() && (await this.rollForSite(draw))) return;
    if (this.mode === 'password' && !this.lower && !this.upper && !this.digits && !this.symbols) this.lower = true;
    for (let i = 0; i < 40; i++) {
      const reply = await pass.engine('gen.generate', this.recipe());
      const text = consumeText(reply.secret);
      if (draw !== this.draw) return;
      this.fitted = false;
      this.drawnBits = Number(reply.json.bits) || 0;
      if (this.mode === 'password') {
        this.buffer = text;
        if (this.prefixIsWhole(text)) return;
      } else {
        this.whole = text;
        return;
      }
    }
  }

  /** After a drag: one made to a site's rules is made again, any other only if its prefix lost a class. */
  async settle() {
    if (this.mode === 'password' && (this.fitted || !this.prefixIsWhole(this.buffer))) await this.roll();
  }

  apply(preset: PresetView) {
    const r = preset.recipe;
    if (r?.Password) {
      const p = r.Password;
      this.mode = 'password';
      this.length = within(LIMITS.length, p.length ?? 20);
      this.lower = p.lower ?? true;
      this.upper = p.upper ?? true;
      this.digits = p.digits ?? true;
      this.symbols = p.symbols ?? true;
      this.noAmbiguous = p.exclude_ambiguous ?? false;
    } else if (r?.Passphrase) {
      const p = r.Passphrase;
      this.mode = 'passphrase';
      this.words = within(LIMITS.words, p.words ?? 4);
      this.separator = p.separator ?? '-';
      this.capitalize = p.capitalize ?? false;
      this.includeDigit = p.include_digit ?? true;
    } else if (r?.Pronounceable) {
      this.mode = 'pronounceable';
      this.syllables = within(LIMITS.syllables, r.Pronounceable.syllables ?? 6);
    } else if (r?.Pin) {
      this.mode = 'pin';
      this.pin = within(LIMITS.pin, r.Pin.length ?? 6);
    } else if (r?.LockPattern) {
      this.mode = 'lock';
      this.dots = within(LIMITS.dots, r.LockPattern.dots ?? 6);
    } else if (typeof r?.Pattern === 'string') {
      this.mode = 'pattern';
      this.pattern = r.Pattern;
    }
  }
}
