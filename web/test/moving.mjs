// Backups, sync, accounts, handing items over and the vault's own settings, in the open web vault.
// The servers are made up here: requests to them never leave the browser.
import { due, noted } from '../../ui/src/settings/schedule.ts';

const HOUR = 3_600_000;
const DAY = 24 * HOUR;
// Chromium warns about a password it finds in a breach, in a box of its own that takes the mouse.
const secret = () => crypto.randomUUID();

/** When a scheduled backup is due, with no browser needed. */
export function schedule({ check }) {
  const now = 100 * DAY;
  const [a, b] = [{ id: 'a', backup: true }, { id: 'b', backup: true }];
  const ids = (list) => list.map((p) => p.id).join();
  check('by hand means nothing is due', ids(due([a], {}, now, 0, 0)) === '');
  check('a place with no copy yet is due', ids(due([a, { id: 'c', backup: false }], {}, now, 1, 0)) === 'a');
  check('a schedule that ran before places kept their own time is not run again at once', ids(due([a], { a: { at_ms: now - HOUR, problem: null } }, now, 1, now - HOUR)) === '');
  let failed = noted(noted(undefined, null, now - DAY, true), 'No answer.', now, true);
  const good = noted(undefined, null, now, true);
  check('a place that failed comes up again, and one with its copy does not', ids(due([a, b], { a: failed, b: good }, now + HOUR, 1, now)) === 'a');
  check('a failure keeps the time of the last copy', failed.ok_ms === now - DAY && failed.failures === 1);
  check('a sync is not taken for a backup', noted(failed, null, now + 1, false).ok_ms === now - DAY && noted(failed, null, now + 1, false).failures === 1);
  failed = noted(noted(failed, 'No answer.', now + HOUR, true), 'No answer.', now + 2 * HOUR, true);
  check('after three failures it waits a few hours', ids(due([a], { a: failed }, now + 3 * HOUR, 1, 0)) === '' && ids(due([a], { a: failed }, now + 8 * HOUR, 1, 0)) === 'a');
  check('a copy that arrives starts the wait over', ids(due([a], { a: noted(failed, null, now, true) }, now + DAY - 1, 1, 0)) === '' && ids(due([a], { a: noted(failed, null, now, true) }, now + DAY, 1, 0)) === 'a');
  check('a clock set back does not hold backups up', ids(due([a], { a: noted(undefined, null, now + 30 * DAY, true) }, now, 1, 0)) === 'a');
}

const CORS = { 'access-control-allow-origin': '*', 'access-control-allow-headers': '*, authorization', 'access-control-allow-methods': 'GET, PUT, DELETE, POST, PROPFIND, MKCOL, MOVE', 'access-control-expose-headers': '*' };

/** A WebDAV server with nothing in it, not even the folder. */
function webdav() {
  const server = { files: new Map(), folder: false, full: false, asked: [] };
  server.answer = (route) => {
    const request = route.request();
    const method = request.method();
    const path = new URL(request.url()).pathname;
    server.asked.push(method);
    const say = (status, body = '') => route.fulfill({ status, headers: CORS, body });
    if (method === 'OPTIONS') return say(204);
    if (method === 'MKCOL') {
      server.folder = true;
      return say(201);
    }
    if (!server.folder) return say(404);
    if (method === 'PROPFIND') {
      const row = (href, inner) => `<d:response><d:href>${href}</d:href><d:propstat><d:prop>${inner}</d:prop></d:propstat></d:response>`;
      const rows = [...server.files].map(([name, bytes]) => row(name, `<d:getcontentlength>${bytes.length}</d:getcontentlength><d:resourcetype/>`));
      return say(207, `<?xml version="1.0"?><d:multistatus xmlns:d="DAV:">${row(path, '<d:resourcetype><d:collection/></d:resourcetype>')}${rows.join('')}</d:multistatus>`);
    }
    if (method === 'PUT') {
      if (server.full) return say(507);
      server.files.set(path, request.postDataBuffer() ?? Buffer.alloc(0));
      return say(201);
    }
    if (method === 'MOVE') {
      const to = new URL(request.headers().destination).pathname;
      server.files.set(to, server.files.get(path));
      server.files.delete(path);
      return say(201);
    }
    if (method === 'DELETE') return say(server.files.delete(path) ? 204 : 404);
    const bytes = server.files.get(path);
    return bytes ? route.fulfill({ status: 200, headers: CORS, body: bytes }) : say(404);
  };
  return server;
}

export async function moving({ page, context, check, unlock, stored, shots }) {
  const button = (name, exact = true) => page.getByRole('button', { name, exact });
  const dialog = page.locator('dialog[open]');
  const seen = (locator, timeout = 5000) => locator.first().waitFor({ timeout }).then(() => true, () => false);
  const shot = (name) => (shots ? page.screenshot({ path: `${shots}/${name}.png` }) : null);
  const until = async (read, ms = 8000) => {
    const end = Date.now() + ms;
    for (;;) {
      const value = await read();
      if (value || Date.now() > end) return value;
      await page.waitForTimeout(100);
    }
  };
  const settings = async (name) => {
    if (await button('Settings').isVisible().catch(() => false)) await button('Settings').click();
    await page.locator('.settings-nav, .settings-list, body').first().getByRole('button', { name, exact: true }).first().click();
  };
  const row = (name) => page.locator('.settings-pane .set-row', { hasText: name }).first();
  const open = (name) => row(name).locator('.hit').click();
  const saved = async (key) => JSON.parse((await stored()).settings.find((s) => s.key === key)?.text || 'null');

  // ---- the vault's name ----

  await settings('Security');
  await open('Vault name');
  await dialog.getByPlaceholder('Its name').fill('   ');
  check('a vault cannot be named with nothing', await dialog.getByRole('button', { name: 'Rename' }).isDisabled());
  await dialog.getByPlaceholder('Its name').fill('  Household ');
  await dialog.getByRole('button', { name: 'Rename' }).click();
  check('a vault can be renamed', await seen(row('Vault name').getByText('Household', { exact: true })));
  await page.waitForTimeout(2500);
  await page.reload();
  await unlock();
  await settings('Security');
  check('its name is kept', await seen(row('Vault name').getByText('Household', { exact: true })));
  await shot('vault-name');

  // ---- a settings file and the vault's copy of the settings ----

  const density = async () => (await saved('prefs')).density;
  await settings('Settings file');
  await open('Import');
  await dialog.getByPlaceholder('Paste settings').fill(JSON.stringify({ format: 'wmpass-settings', version: 1, density: 'spacious' }));
  await dialog.getByRole('button', { name: 'Import', exact: true }).click();
  check('a settings file is taken', !!(await until(async () => (await density()) === 'spacious')), (await dialog.allTextContents()).join(' ').slice(0, 200));
  await page.waitForTimeout(2500);
  // As another device would find it: with nothing set here, the vault's copy of it comes in.
  await page.evaluate(
    () =>
      new Promise((resolve) => {
        const request = indexedDB.open('wmpass', 1);
        request.onsuccess = () => {
          const store = request.result.transaction('settings', 'readwrite').objectStore('settings');
          store.get('prefs').onsuccess = (event) => {
            const prefs = { ...JSON.parse(event.target.result), density: 'comfortable' };
            store.put(JSON.stringify(prefs), 'prefs').onsuccess = () => {
              request.result.close();
              resolve();
            };
          };
        };
      }),
  );
  await page.reload();
  await unlock();
  check('what the file set reached the vault', !!(await until(async () => (await density()) === 'spacious')));
  await settings('Settings file');
  await open('Reset all customization');
  await button('Reset').click();
  await until(async () => (await density()) === 'comfortable');
  await page.waitForTimeout(2500);
  await page.reload();
  await unlock();
  await page.waitForTimeout(1500);
  check('a reset is not undone by the vault’s copy', (await density()) === 'comfortable', await density());

  // ---- a KeePass export ----

  await settings('Export');
  await open('KeePass database');
  const kdbx = secret();
  const write = dialog.getByRole('button', { name: 'Export', exact: true });
  await dialog.getByPlaceholder('Password', { exact: true }).fill('short');
  await dialog.getByPlaceholder('Confirm password').fill('short');
  check('a short export password is refused', (await write.isDisabled()) && (await seen(dialog.getByText('Use at least 8 characters.'))));
  await dialog.getByPlaceholder('Password', { exact: true }).fill(kdbx);
  check('two that differ are refused', (await write.isDisabled()) && (await seen(dialog.getByText('Passwords do not match.'))));
  await dialog.getByPlaceholder('Confirm password').fill(kdbx);
  const download = page.waitForEvent('download', { timeout: 60_000 });
  await write.click();
  check('the same one twice writes the file', (await (await download).suggestedFilename()) === 'wm-pass.kdbx');
  await open('KeePass database');
  check('the fields are empty the next time', (await dialog.getByPlaceholder('Password', { exact: true }).inputValue()) === '');
  await dialog.getByRole('button', { name: 'Cancel' }).click();

  // ---- a place is checked before it is kept ----

  const dav = webdav();
  await context.route('https://dav.test/**', dav.answer);
  await context.route('https://down.test/**', (route) => route.abort('connectionrefused'));
  await settings('Backups');
  await open('Add a place');
  await dialog.getByLabel('Kind of place').selectOption({ label: await dialog.locator('option', { hasText: 'WebDAV' }).evaluate((option) => option.label) });
  await dialog.getByPlaceholder('A name for it').fill('Test server');
  await dialog.getByPlaceholder('https://example.com/remote.php/dav/files/you/').fill('https://down.test/files/');
  await dialog.getByPlaceholder('User name').fill('sample');
  await dialog.getByPlaceholder('Password', { exact: true }).fill(secret());
  await dialog.getByRole('button', { name: 'Save', exact: true }).click();
  const said = await until(async () => (await dialog.locator('.danger-text').allTextContents()).join(' '));
  check('a server that does not answer keeps the dialog open and says why', /^[A-Z].*\.$/.test(said), said);
  check('and nothing is kept', (await row('Test server').count()) === 0);
  await shot('place-refused');
  await dialog.getByPlaceholder('https://example.com/remote.php/dav/files/you/').fill('https://dav.test/files/');
  await dialog.getByRole('button', { name: 'Save', exact: true }).click();
  check('one that answers is kept', await seen(row('Test server')));
  check('its missing folder is made', dav.folder);
  check('the first backup reaches it', !!(await until(async () => [...dav.files.keys()].some((name) => name.endsWith('.wmbackup')))), [...dav.files.keys()].join());
  check('its row says when', await seen(row('Test server').getByText(/^Last copy /)));
  dav.full = true;
  await button('Back up to Test server now').click();
  check('a backup that fails says so in red on its row', await seen(row('Test server').locator('.sub.danger-text')));

  // ---- the same place, for sync ----

  await settings('Sync and accounts');
  check('a place not used for sync shows no old failure', await seen(row('Test server').getByText('Not used for sync')));
  await row('Test server').getByRole('switch').click();
  await button('Sync now').click();
  check('a sync that fails says so on the row of its place', await seen(row('Test server').locator('.sub.danger-text')));
  await shot('sync-place-failed');
  dav.full = false;
  await button('Sync now').click();
  check('and one that works clears it', await seen(row('Test server').getByText('Syncs this vault')));
  await open('Test server');
  check('the row opens the place', (await seen(dialog.getByText('Change the details'))) && (await dialog.getByText('Bring back a copy').count()) === 0);
  await dialog.locator('.set-row', { hasText: 'Stop using it' }).locator('.hit').click();
  await button('Stop using it').last().click();
  check('it can be dropped from here', !!(await until(async () => (await row('Test server').count()) === 0)));

  // ---- accounts ----

  let bitwarden = false;
  await context.route('https://vw.test/**', (route) => {
    const request = route.request();
    const json = (status, body) => route.fulfill({ status, headers: { ...CORS, 'content-type': 'application/json' }, body: JSON.stringify(body) });
    if (request.method() === 'OPTIONS') return route.fulfill({ status: 204, headers: CORS });
    if (!bitwarden) return route.fulfill({ status: 200, headers: CORS, body: '<html>Not that</html>' });
    if (request.url().includes('prelogin')) return json(200, { kdf: 0, kdfIterations: 600000 });
    return json(400, { error: 'invalid_grant', error_description: 'invalid_username_or_password', ErrorModel: { Message: 'Username or password is incorrect. Try again.' } });
  });
  await open('Add an account');
  await dialog.getByRole('button', { name: 'Own server' }).or(dialog.getByRole('radio', { name: 'Own server' })).first().click();
  await dialog.getByPlaceholder('https://vault.example.com').fill('https://vw.test/');
  await dialog.getByPlaceholder('Email').fill('sample@example.com');
  await dialog.getByRole('button', { name: 'Add', exact: true }).click();
  const refused = await until(async () => (await dialog.locator('.danger-text').allTextContents()).join(' '));
  check('an address that is not a Bitwarden server is refused', /Bitwarden/.test(refused), refused);
  check('and the account is not kept', ((await saved('accounts'))?.list ?? []).length === 0);
  bitwarden = true;
  await dialog.getByRole('button', { name: 'Add', exact: true }).click();
  await dialog.getByRole('button', { name: 'Later' }).click({ timeout: 5000 });
  check('one that answers is, and its row says it has not been opened', await seen(row('vw.test').getByText('sample@example.com on vw.test. Not signed in yet')));
  await open('vw.test');
  await dialog.locator('.set-row', { hasText: 'Change the details' }).locator('.hit').click();
  await dialog.getByPlaceholder('A name for the door, such as Work').fill('Work');
  await dialog.getByRole('button', { name: 'Save', exact: true }).click();
  check('its details can be changed', await seen(row('Work')));
  await open('Work');
  await shot('account-menu');
  await dialog.locator('.set-row', { hasText: 'Open it now' }).locator('.hit').click();
  await page.waitForSelector('.door-card');
  check('opening it leads to the door with it chosen', await seen(page.getByRole('heading', { name: 'Work' })));
  await page.locator('input[type=password]').first().fill(secret());
  await page.keyboard.press('Enter');
  check('a first sign-in that fails offers a way to fix it', await seen(button('Change the details'), 30_000), (await page.locator('.danger-text').allTextContents()).join(' '));
  await shot('account-stuck');
  await button('Remove this account').click();
  check('and a way to drop it', !!(await until(async () => (await saved('accounts')).list.length === 0)) && (await seen(page.getByRole('heading', { name: 'WM Pass' }))));
  await unlock();

  // ---- a nested vault, removed ----

  const linked = async () => (await stored()).files.filter((file) => file.key.startsWith('linked/')).length;
  await settings('Sync and accounts');
  await open('Nested and shared vaults');
  await open('A nested vault');
  await dialog.getByPlaceholder('Its name, such as Work').fill('Inner');
  await dialog.getByPlaceholder('Its own password').fill(secret());
  await dialog.getByRole('button', { name: 'Make it' }).click();
  check('a nested vault is made', (await seen(row('Inner'), 30_000)) && (await linked()) === 1);
  await button('Remove Inner').click();
  check('removing it names it and says what goes', (await seen(page.getByText('Remove Inner?'))) && (await seen(page.getByText(/deleted for good/))));
  await shot('nested-remove');
  await button('Remove it').click();
  check('its row and its file go', !!(await until(async () => (await row('Inner').count()) === 0 && (await linked()) === 0)));
  await open('Join someone’s shared vault');
  await dialog.getByPlaceholder('Your name, as the others will see it').fill('Sample');
  await dialog.getByRole('button', { name: 'Make my code' }).click();
  await dialog.getByRole('button', { name: 'Close' }).click();
  await button('Stop waiting for this invitation').click();
  await button('Stop waiting').click();
  check('a join still waiting can be given up', !!(await until(async () => (await button('Stop waiting for this invitation').count()) === 0)));

  // ---- a shared vault, with the code for it scanned ----

  await open('Join someone’s shared vault');
  await dialog.getByPlaceholder('Your name, as the others will see it').fill('Sample');
  await dialog.getByRole('button', { name: 'Make my code' }).click();
  const code = dialog.locator('svg[aria-label="QR code"]');
  await code.waitFor();
  const picture = await code.screenshot({ scale: 'css' });
  const words = await dialog.locator('.mono').textContent();
  await dialog.getByRole('button', { name: 'Close' }).click();
  await open('A shared vault');
  await dialog.getByPlaceholder('Its name, such as Family').fill('Circle');
  await dialog.getByPlaceholder('Your name, as the others will see it').fill('Owner');
  await dialog.getByRole('button', { name: 'Fixture folder' }).click();
  await dialog.getByRole('button', { name: 'Make it' }).click();
  check('a shared vault is made at a place', await seen(row('Circle'), 30_000), (await dialog.locator('.danger-text').allTextContents()).join(' '));
  await row('Circle').getByRole('button', { name: 'People' }).click();
  await dialog.getByRole('button', { name: 'Scan it' }).click();
  const chooser = page.waitForEvent('filechooser');
  await button('Choose a picture').click();
  await (await chooser).setFiles({ name: 'code.png', mimeType: 'image/png', buffer: picture });
  check('scanning a member’s code reads who it is', (await seen(dialog.getByText('Is this Sample?'))) && (await seen(dialog.getByText(words, { exact: true }))), (await dialog.locator('.danger-text').allTextContents()).join(' '));
  await dialog.getByRole('button', { name: 'It matches' }).click();
  check('and makes their invitation', await seen(dialog.locator('svg[aria-label="QR code"]')));
  await shot('invitation');
  await dialog.getByRole('button', { name: 'Close' }).click();
  await button('Leave Circle').click();
  await shot('shared-leave');
  await button('Leave it').click();
  check('a shared vault can be left', !!(await until(async () => (await row('Circle').count()) === 0)));

  // ---- what only the desktop app and the phone can do ----

  await settings('Sync and accounts');
  check('handing over an item is not offered in a browser', (await row('Receive an item').count()) === 0);
  await button('Back to the vault').click();
}

/** Last, since it ends with the vault erased: the door's wait and a wipe, with quick unlock set up. */
export async function duress({ page, check, unlock, stored }) {
  const button = (name) => page.getByRole('button', { name, exact: true });
  const dialog = page.locator('dialog[open]');
  const shut = () => page.waitForSelector('.door-card');
  const quick = button('Unlock with a passkey');
  const opened = (timeout = 15_000) => page.waitForFunction(() => !document.querySelector('.door-card'), null, { timeout }).then(() => true, () => false);
  const keys = async () => (await stored()).settings.filter((s) => s.key.startsWith('quick.')).length;
  const row = (name) => page.locator('.settings-pane .set-row', { hasText: name }).first();

  await page.reload();
  await unlock();
  await button('Settings').click();
  await button('Security').first().click();
  check('quick unlock is set up', (await keys()) === 1);
  await row('Wipe password').locator('.hit').click();
  const wiping = crypto.randomUUID();
  await dialog.getByPlaceholder('Password', { exact: true }).fill(wiping);
  await dialog.getByRole('button', { name: 'Add', exact: true }).click();
  await dialog.waitFor({ state: 'detached' });
  await page.waitForTimeout(2500);

  await row('Lock and refuse passwords now').locator('.hit').click();
  await button('Lock it').click();
  await shut();
  check('quick unlock is refused during a wait', await quick.isDisabled());
  await page.reload();
  await shut();
  await quick.waitFor();
  check('a reload does not end the wait', (await quick.isDisabled()) && (await page.getByText('Too many attempts').count()) === 1);
  // The hour passes.
  await page.clock.install({ time: Date.now() + 2 * HOUR });
  await page.reload();
  await shut();
  await quick.click();
  check('once it is over, quick unlock opens the vault', await opened());

  await page.reload();
  await shut();
  await page.locator('input[type=password]').first().fill(wiping);
  await page.keyboard.press('Enter');
  check('a wipe password leaves no vault to unlock', await page.getByRole('button', { name: 'Create vault' }).waitFor({ timeout: 60_000 }).then(() => true, () => false));
  const left = await stored();
  check('no key for quick unlock is left', left.settings.every((s) => !s.key.startsWith('quick.')), left.settings.map((s) => s.key).join());
  check('nor any file of the vault', left.files.length === 0, left.files.map((f) => f.key).join());
}

