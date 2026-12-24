// Backups, sync, accounts, handing items over and the vault's own settings, in the open web vault.
// The servers are made up here: requests to them never leave the browser.
import { readFile } from 'node:fs/promises';
import { copyName, madeAt, newestFirst, outdated } from '../../ui/src/settings/copies.ts';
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

/** Which copies at a place are the old ones, with no browser needed. */
export function rotation({ check }) {
  const at = (day) => copyName(new Date(Date.UTC(2026, 0, day, 9, 30, 5)));
  const file = (day, modified_ms = 0) => ({ name: at(day), modified_ms });
  const names = (list) => list.map((f) => f.name).join();
  check('a copy is called by the time it was made', at(4) === 'wmpass-backup-20260104-093005.wmbackup' && madeAt(at(4)) === Date.UTC(2026, 0, 4, 9, 30, 5));
  const shuffled = [file(2), file(4), file(1), file(3)];
  check('where a place gives no times, as Git does not, the oldest copies go', names(outdated(shuffled, at(4), 2)) === names([file(2), file(1)]));
  // Copied over by hand in the wrong order: the place's own times say the opposite.
  const moved = [file(1, 900), file(2, 800), file(3, 700), file(4, 600)];
  check('a place’s own times do not decide it either', names(outdated(moved, at(4), 3)) === at(1) && names(newestFirst(moved)) === names([file(4), file(3), file(2), file(1)]));
  check('the copy just made stays, whatever the clock says', names(outdated([file(1), file(8), file(9)], at(1), 1)) === at(8));
  const others = [...shuffled, { name: 'wmpass-backup-mine.wmbackup', modified_ms: 0 }, { name: 'notes.txt', modified_ms: 0 }, { name: 'a.wmsync', modified_ms: 0 }];
  check('nothing else at the place is counted or removed', names(outdated(others, at(4), 3)) === at(1));
  check('0 keeps every copy', outdated(shuffled, at(4), 0).length === 0);
}

const CORS = { 'access-control-allow-origin': '*', 'access-control-allow-headers': '*, authorization', 'access-control-allow-methods': 'GET, PUT, DELETE, POST, PROPFIND, MKCOL, MOVE', 'access-control-expose-headers': '*' };

/** A WebDAV server with nothing in it, not even the folder. */
function webdav() {
  const server = { files: new Map(), folder: false, full: false, asked: [], hold: null };
  server.answer = async (route) => {
    const request = route.request();
    await server.hold;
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
  const networkOn = async () => (await saved('prefs')).network_allowed === true;
  /** Something to wait on, and what ends the wait. */
  const held = () => {
    let release;
    const wait = new Promise((done) => (release = done));
    return { wait, release };
  };
  /** While it is on, a vault file cannot be written, as on a full disk. */
  const fullDisk = (on) =>
    page.evaluate((on) => {
      const put = (IDBObjectStore.prototype.realPut ??= IDBObjectStore.prototype.put);
      IDBObjectStore.prototype.put = on
        ? function (value, key) {
            if (String(key).startsWith('vaults/')) throw new DOMException('no space is left.', 'QuotaExceededError');
            return put.call(this, value, key);
          }
        : put;
    }, on);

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
  check('nor are network features turned on', !(await networkOn()));
  await shot('place-refused');
  await dialog.getByPlaceholder('https://example.com/remote.php/dav/files/you/').fill('https://dav.test/files/');
  const slow = held();
  dav.hold = slow.wait;
  const call = page.waitForRequest('https://dav.test/**');
  await dialog.getByRole('button', { name: 'Save', exact: true }).click();
  await call;
  await dialog.getByRole('button', { name: 'Cancel' }).click();
  slow.release();
  await until(() => dav.folder);
  await page.waitForTimeout(1000);
  check('one cancelled while it is checked is not kept either', (await row('Test server').count()) === 0 && dav.files.size === 0 && !(await networkOn()), `${dav.files.size} files`);
  dav.hold = null;
  dav.folder = false;
  await open('Add a place');
  await dialog.getByLabel('Kind of place').selectOption({ label: await dialog.locator('option', { hasText: 'WebDAV' }).evaluate((option) => option.label) });
  await dialog.getByPlaceholder('A name for it').fill('Test server');
  await dialog.getByPlaceholder('https://example.com/remote.php/dav/files/you/').fill('https://dav.test/files/');
  await dialog.getByPlaceholder('User name').fill('sample');
  await dialog.getByPlaceholder('Password', { exact: true }).fill(secret());
  await dialog.getByRole('button', { name: 'Save', exact: true }).click();
  check('one that answers is kept', await seen(row('Test server')));
  check('its missing folder is made', dav.folder);
  check('keeping it turns network features on', await networkOn());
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
  let answering = null;
  await context.route('https://vw.test/**', async (route) => {
    const request = route.request();
    await answering;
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
  // An address kept by an earlier version could end in a slash. Another name does not make it another account.
  const list = async () => (await saved('accounts')).list;
  const change = async (label) => {
    await open('Work');
    await dialog.locator('.set-row', { hasText: 'Change the details' }).locator('.hit').click();
    await dialog.getByPlaceholder('A name for the door, such as Work').fill(label);
  };
  await page.waitForTimeout(2500);
  await page.evaluate(
    (id) =>
      new Promise((resolve) => {
        const request = indexedDB.open('wmpass', 1);
        request.onsuccess = () => {
          const change = request.result.transaction(['settings', 'files'], 'readwrite');
          const settings = change.objectStore('settings');
          settings.get('accounts').onsuccess = (event) => {
            const kept = JSON.parse(event.target.result);
            kept.list[0].server += '/';
            kept.list[0].opened = true;
            settings.put(JSON.stringify(kept), 'accounts');
            change.objectStore('files').put(new Uint8Array([1, 2, 3]), `accounts/${id}.cache`);
          };
          change.oncomplete = () => {
            request.result.close();
            resolve();
          };
        };
      }),
    (await list())[0].id,
  );
  await page.reload();
  await unlock();
  await settings('Sync and accounts');
  const offline = async () => (await stored()).files.some((file) => file.key.endsWith('.cache'));
  const stuck = held();
  answering = stuck.wait;
  await change('Office');
  await dialog.getByRole('button', { name: 'Save', exact: true }).click();
  check('an account is renamed without asking its server', await seen(row('Office')));
  check('and its offline copy stays', (await offline()) && (await list())[0].server === 'https://vw.test');
  await open('Office');
  await dialog.locator('.set-row', { hasText: 'Change the details' }).locator('.hit').click();
  await dialog.getByPlaceholder('Email').fill('other@example.com');
  const asked = page.waitForRequest('https://vw.test/**');
  await dialog.getByRole('button', { name: 'Save', exact: true }).click();
  await asked;
  await page.keyboard.press('Escape');
  await dialog.first().waitFor({ state: 'detached' });
  stuck.release();
  answering = null;
  await page.waitForTimeout(1000);
  check('a change given up while the server is asked is not made', (await list())[0].email === 'sample@example.com' && (await offline()));
  await page.evaluate(
    () =>
      new Promise((resolve) => {
        const request = indexedDB.open('wmpass', 1);
        request.onsuccess = () => {
          const settings = request.result.transaction('settings', 'readwrite').objectStore('settings');
          settings.get('accounts').onsuccess = (event) => {
            const kept = JSON.parse(event.target.result);
            Object.assign(kept.list[0], { label: 'Work', opened: false });
            settings.put(JSON.stringify(kept), 'accounts').onsuccess = () => {
              request.result.close();
              resolve();
            };
          };
        };
      }),
  );
  await page.reload();
  await unlock();
  await settings('Sync and accounts');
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

  // A file inside it goes from the disk with the attachment.
  const attached = async () => (await stored()).files.filter((file) => file.key.startsWith('blobs/')).length;
  const before = await attached();
  await open('Inner');
  await button('Add an item').click();
  await page.getByRole('menuitem', { name: 'Login', exact: true }).click();
  await page.waitForFunction(() => document.activeElement?.getAttribute('aria-label') === 'Name');
  await page.getByLabel('Name', { exact: true }).fill('Inside');
  const fold = page.locator('button[aria-expanded]', { hasText: 'Files, links and reminder' }).first();
  if ((await fold.getAttribute('aria-expanded')) === 'false') await fold.click();
  const picking = page.waitForEvent('filechooser');
  await button('Attach a file').click();
  await (await picking).setFiles({ name: 'inside.txt', mimeType: 'text/plain', buffer: Buffer.from('one two') });
  await button('Save').click();
  const inside = page.locator('.detail-body').getByRole('button', { name: 'inside.txt' });
  check('a file can be kept inside it', (await seen(inside)) && (await attached()) === before + 1, `${await attached()} files, ${before} before`);
  await inside.click();
  await page.getByRole('menuitem', { name: /^Remove/ }).click();
  await dialog.getByRole('button', { name: /^(Remove|Delete)/ }).click();
  check('and goes from the disk when it is removed', !!(await until(async () => (await attached()) === before)), `${await attached()} files, ${before} before`);
  await settings('Sync and accounts');
  await open('Nested and shared vaults');
  await page.locator('.settings-pane .set-row', { hasText: 'Back to the vault it lives in' }).locator('.hit').click();
  await button('Remove Inner').click();
  check('removing it names it and says what goes', (await seen(page.getByText('Remove Inner?'))) && (await seen(page.getByText(/deleted for good/))));
  await shot('nested-remove');
  await button('Remove it').click();
  check('its row and its file go', !!(await until(async () => (await row('Inner').count()) === 0 && (await linked()) === 0)));
  await open('A nested vault');
  await dialog.getByPlaceholder('Its name, such as Work').fill('Kept');
  await dialog.getByPlaceholder('Its own password').fill(secret());
  await dialog.getByRole('button', { name: 'Make it' }).click();
  await seen(row('Kept'), 30_000);
  await fullDisk(true);
  await button('Remove Kept').click();
  await button('Remove it').click();
  check('one stays on the disk while the vault around it cannot be saved, and that is said', (await seen(page.getByText('The vault could not be saved. No space is left.'))) && (await linked()) === 1);
  await fullDisk(false);
  await open('Join someone’s shared vault');
  await dialog.getByPlaceholder('Your name, as the others will see it').fill('Sample');
  await dialog.getByRole('button', { name: 'Make my code' }).click();
  await dialog.getByRole('button', { name: 'Close' }).click();
  await button('Stop waiting for this invitation').click();
  await button('Stop waiting').click();
  check('a join still waiting can be given up', !!(await until(async () => (await button('Stop waiting for this invitation').count()) === 0)));
  check('the next save that works takes the file with it', !!(await until(async () => (await linked()) === 0)));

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

  // ---- one item handed over, from one tab to another by pictures of the two codes ----

  await button('Back to the vault').click();
  const handed = secret();
  await button('Add an item').click();
  await page.getByRole('menuitem', { name: 'Login', exact: true }).click();
  await page.waitForFunction(() => document.activeElement?.getAttribute('aria-label') === 'Name');
  await page.getByLabel('Name', { exact: true }).fill('Handed over');
  await page.getByLabel('Password', { exact: true }).first().fill(handed);
  await button('Save').click();
  await page.locator('.detail-body').getByText('Handed over', { exact: true }).first().waitFor({ timeout: 8000 });
  await page.waitForTimeout(2500);

  const other = await context.newPage();
  await other.goto(page.url());
  await other.waitForSelector('.door-card');
  await unlock(other);
  await other.getByRole('button', { name: 'Settings', exact: true }).click();
  await other.getByRole('button', { name: 'Sync and accounts', exact: true }).first().click();
  const receive = other.locator('.settings-pane .set-row', { hasText: 'Receive an item' }).first();
  check('receiving an item is offered in a browser', await seen(receive));
  await receive.locator('.hit').click();
  const offer = other.locator('.settings-pane svg[aria-label="QR code"]');
  check('and shows a code to take it by', await seen(offer), (await other.locator('.danger-text').allTextContents()).join(' '));

  await page.bringToFront();
  await button('More').click();
  await page.getByRole('menuitem', { name: 'Send to a device' }).click();
  await dialog.getByRole('button', { name: 'Scan it' }).click();
  const offered = page.waitForEvent('filechooser');
  await button('Choose a picture').click();
  await (await offered).setFiles({ name: 'offer.png', mimeType: 'image/png', buffer: await offer.screenshot({ scale: 'css' }) });
  const answer = dialog.locator('svg[aria-label="QR code"]');
  check('the item is sealed to that code', await seen(answer), (await dialog.locator('.danger-text').allTextContents()).join(' '));
  await shot('handover-sealed');
  const sealed = await dialog.getByLabel('Sealed item').inputValue();
  check('what is shown does not hold the password', sealed.startsWith('wmpass-share:1:') && !sealed.includes(handed));
  const answered = await answer.screenshot({ scale: 'css' });
  await dialog.getByRole('button', { name: 'Close' }).last().click();

  await other.bringToFront();
  await other.getByRole('button', { name: 'Scan it' }).click();
  const taken = other.waitForEvent('filechooser');
  await other.getByRole('button', { name: 'Choose a picture' }).click();
  await (await taken).setFiles({ name: 'answer.png', mimeType: 'image/png', buffer: answered });
  check('the other side opens it', await seen(other.locator('.detail-body').getByText('Handed over', { exact: true }), 8000), (await other.locator('.danger-text').allTextContents()).join(' '));
  await other.waitForTimeout(2500);
  await other.close();
  await page.reload();
  await unlock();
  const same = page.locator('[role=listbox] [role=option]', { hasText: 'Handed over' });
  check('and keeps it, as an item of its own', !!(await until(async () => (await same.count()) === 2)), `${await same.count()} items`);
  let whole = 0;
  for (const i of [0, 1]) {
    await same.nth(i).click();
    await page.locator('.detail-body').getByRole('button', { name: 'Show Password' }).first().click();
    if (await seen(page.locator('.detail-body').getByText(handed))) whole++;
  }
  check('with its password', whole === 2, `${whole} of 2`);

  // ---- a backup brought back over the vault it was made from ----

  await settings('Backups');
  const kept = page.waitForEvent('download');
  await button('Save a file').click();
  const backup = await (await kept).path();
  await button('Back to the vault').click();
  await same.first().click();
  await button('More').click();
  await page.getByRole('menuitem', { name: 'Move to trash' }).click();
  await until(async () => (await same.count()) === 1);
  await page.waitForTimeout(2500);
  const bringBack = async () => {
    await page.reload();
    await page.waitForSelector('.door-card');
    await button('Add another vault or account').click();
    const chosen = page.waitForEvent('filechooser');
    await dialog.getByRole('button', { name: /^Restore from a file/ }).click();
    await (await chosen).setFiles({ name: 'wm-pass.wmbackup', mimeType: 'application/octet-stream', buffer: await readFile(backup) });
    return seen(dialog.getByText('Replace the vault on this device?'));
  };
  check('a backup of the vault that is here asks before taking its place', await bringBack());
  await shot('restore-asks');
  await dialog.getByRole('button', { name: 'Cancel' }).click();
  await dialog.getByRole('button', { name: 'Close' }).click();
  await unlock();
  check('saying no leaves the vault as it was', !!(await until(async () => (await same.count()) === 1)), `${await same.count()} items`);
  await bringBack();
  await button('Replace it').click();
  await dialog.first().waitFor({ state: 'detached' });
  await unlock();
  check('saying yes brings the backup back', !!(await until(async () => (await same.count()) === 2)), `${await same.count()} items`);
}

/** Last, since it ends with the vault erased: the door's wait and a wipe, with quick unlock set up. */
/** A lock and a panic with a change that cannot be saved: both lock, and the change comes back. */
export async function locking({ page, check, unlock, stored, shots }) {
  const button = (name) => page.getByRole('button', { name, exact: true });
  const dialog = page.locator('dialog[open]');
  const seen = (locator, timeout = 8000) => locator.first().waitFor({ timeout }).then(() => true, () => false);
  const until = async (read, ms = 8000) => {
    const end = Date.now() + ms;
    for (;;) {
      const value = await read();
      if (value || Date.now() > end) return value;
      await page.waitForTimeout(100);
    }
  };
  const row = (name) => page.locator('.settings-pane .set-row', { hasText: name }).first();
  const heldFiles = async () => (await stored()).files.filter((file) => file.key.startsWith('held/')).length;
  const item = (name) => page.locator('[role=listbox] [role=option]', { hasText: name });
  /** What is written under these names is refused, as on a full disk. */
  const refuse = (starts) =>
    page.evaluate((starts) => {
      const put = (IDBObjectStore.prototype.realPut ??= IDBObjectStore.prototype.put);
      IDBObjectStore.prototype.put = function (value, key) {
        if (starts.some((start) => String(key).startsWith(start))) throw new DOMException('no space is left.', 'QuotaExceededError');
        return put.call(this, value, key);
      };
    }, starts);
  /** The folder a shared vault is in: `works`, `refuses` or `hangs`. */
  const place = (how) =>
    page.evaluate((how) => {
      const files = FileSystemFileHandle.prototype;
      const real = (files.realWritable ??= files.createWritable);
      files.createWritable = how === 'works' ? real : () => (how === 'hangs' ? new Promise(() => {}) : Promise.reject(new Error('It cannot be reached.')));
    }, how);
  const add = async (name) => {
    await button('Add an item').click();
    await page.getByRole('menuitem', { name: 'Login', exact: true }).click();
    await page.waitForFunction(() => document.activeElement?.getAttribute('aria-label') === 'Name');
    await page.getByLabel('Name', { exact: true }).fill(name);
    await button('Save').click();
    await page.locator('.detail-body').getByText(name, { exact: true }).first().waitFor({ timeout: 8000 });
  };
  const settings = async (name) => {
    await button('Settings').click();
    await page.locator('.settings-nav, .settings-list, body').first().getByRole('button', { name, exact: true }).first().click();
  };
  /** Locks in either way, and says whether the door came within the time a lock may take. */
  const lock = async (panic) => {
    if (panic) {
      await settings('Security');
      await row('Lock and refuse passwords now').locator('.hit').click();
      await button('Lock it').click();
    } else await button('Lock').first().click();
    return seen(page.locator('.door-card'), 9000);
  };
  const waiting = async () => (await page.getByText('Too many attempts').count()) === 1;
  /** The hour goes by. */
  const waitOver = async () => {
    await page.evaluate(
      () =>
        new Promise((resolve) => {
          const request = indexedDB.open('wmpass', 1);
          request.onsuccess = () => {
            const store = request.result.transaction('settings', 'readwrite').objectStore('settings');
            store.get('door').onsuccess = (event) => {
              store.put(JSON.stringify({ ...JSON.parse(event.target.result), retry_at: 0 }), 'door').onsuccess = () => {
                request.result.close();
                resolve();
              };
            };
          };
        }),
    );
    await page.reload();
    await page.waitForSelector('.door-card');
  };
  const backIn = page.getByText('A change was put back');
  const ok = () => dialog.getByRole('button', { name: 'OK', exact: true }).click();

  await page.reload();
  await unlock();
  for (const panic of [false, true]) {
    const how = panic ? 'a panic' : 'a lock';
    const name = `Kept through ${how}`;
    await refuse(['vaults/']);
    await add(name);
    check(`${how} locks a vault that cannot be saved`, await lock(panic));
    check('and keeps the change sealed', (await heldFiles()) === 1, `${await heldFiles()} files`);
    if (panic) check('with every password refused for an hour', await waiting());
    await refuse([]);
    if (panic) await waitOver();
    await unlock();
    check('the next unlock says the change is back', await seen(backIn));
    if (shots && !panic) await page.screenshot({ path: `${shots}/put-back.png` });
    await ok();
    check('and it is', await seen(item(name)));
    check('once it is saved, the sealed copy goes', !!(await until(async () => (await heldFiles()) === 0)));
    await page.reload();
    await unlock();
    check('it is in the vault’s own file now', (await seen(item(name))) && (await backIn.count()) === 0);
  }

  // Not even the sealed copy fits: it stays in memory for as long as the page is open.
  await refuse(['vaults/', 'held/']);
  await add('Kept in memory');
  check('with no room at all, the vault still locks', (await lock(false)) && (await heldFiles()) === 0);
  await refuse([]);
  await unlock();
  check('and the change is there when it opens', (await seen(backIn)) && (await item('Kept in memory').count()) === 1);
  await ok();
  await until(async () => (await heldFiles()) === 0);

  // The hour cannot be written down either. That is no reason to stay open.
  await refuse(['vaults/', 'door']);
  await add('Kept with no wait');
  check('a panic whose wait cannot be saved locks', await lock(true));
  check('and says so', await seen(page.getByText(/the hour could not be written to the disk/)));
  await page.reload();
  await page.waitForSelector('.door-card');
  await unlock();
  check('its change is back too', (await seen(backIn)) && (await item('Kept with no wait').count()) === 1);
  await ok();

  // A shared vault, whose place refuses or never answers.
  await settings('Sync and accounts');
  await row('Nested and shared vaults').locator('.hit').click();
  await row('A shared vault').locator('.hit').click();
  await dialog.getByPlaceholder('Its name, such as Family').fill('Far');
  await dialog.getByPlaceholder('Your name, as the others will see it').fill('Owner');
  await dialog.getByRole('button', { name: 'Fixture folder' }).click();
  await dialog.getByRole('button', { name: 'Make it' }).click();
  await row('Far').waitFor({ timeout: 30_000 });
  const goIn = async (name) => {
    await settings('Sync and accounts');
    await row('Nested and shared vaults').locator('.hit').click();
    await row(name).locator('.hit').click();
    await page.waitForFunction(() => !document.querySelector('.settings-pane'), null, { timeout: 8000 }).catch(() => {});
  };
  await page.waitForTimeout(1000);
  await page.reload();
  await unlock();
  // A panic is not offered inside one here.
  for (const state of ['hangs', 'refuses']) {
    const name = `Far away, ${state}`;
    await goIn('Far');
    await place(state);
    await add(name);
    check(`a lock inside a shared vault locks when its place ${state}`, await lock(false));
    check('and keeps the change sealed', (await heldFiles()) === 1, `${await heldFiles()} files`);
    await page.reload();
    await page.waitForSelector('.door-card');
    await unlock();
    check('the next unlock says where the change waits', await seen(page.getByText(/the change goes in when you next open Far/)));
    await ok();
    await goIn('Far');
    check('and it goes in when the shared vault opens', (await seen(backIn)) && (await item(name).count()) === 1);
    await ok();
    check('once it is saved there, the sealed copy goes', !!(await until(async () => (await heldFiles()) === 0)));
    await page.reload();
    await unlock();
  }

  // A nested vault's file is on this device, so its change goes back in at once.
  await settings('Sync and accounts');
  await row('Nested and shared vaults').locator('.hit').click();
  await row('A nested vault').locator('.hit').click();
  await dialog.getByPlaceholder('Its name, such as Work').fill('Near');
  await dialog.getByPlaceholder('Its own password').fill(secret());
  await dialog.getByRole('button', { name: 'Make it' }).click();
  await row('Near').waitFor({ timeout: 30_000 });
  await page.waitForTimeout(1000);
  await page.reload();
  await unlock();
  await goIn('Near');
  await refuse(['linked/']);
  await add('Nearby');
  check('a lock inside a nested vault that cannot be saved locks', (await lock(false)) && (await heldFiles()) === 1);
  await refuse([]);
  await unlock();
  check('the next unlock puts its change back in its file', (await seen(page.getByText(/the change is in Near again/))) && (await heldFiles()) === 0);
  await ok();
  await goIn('Near');
  check('and it is there when the nested vault opens', await seen(item('Nearby')));

  // A KeePass file, which only its own password opens.
  const file = [...(await readFile(new URL('../../crates/wmpass-core/tests/fixtures/keepass/kpxc-kdbx40-password.kdbx', import.meta.url)))];
  await page.evaluate(
    (file) =>
      new Promise((resolve) => {
        const request = indexedDB.open('wmpass', 1);
        request.onsuccess = () => {
          const change = request.result.transaction(['settings', 'files'], 'readwrite');
          const list = [{ id: 'fixture-file', kind: 'kdbx', label: 'Fixture file', server: '', region: '', email: '', uri: '' }];
          change.objectStore('settings').put(JSON.stringify({ list, device: 'fixture', last: '' }), 'accounts');
          change.objectStore('files').put(new Uint8Array(file), 'accounts/fixture-file.kdbx');
          change.oncomplete = () => {
            request.result.close();
            resolve();
          };
        };
      }),
    file,
  );
  const openFile = async () => {
    await button('Fixture file').click();
    await page.locator('input[type=password]').first().fill('xc-pw');
    await page.keyboard.press('Enter');
    await page.waitForFunction(() => !document.querySelector('.door-card'), null, { timeout: 60_000 });
  };
  await page.reload();
  await page.waitForSelector('.door-card');
  await openFile();
  await refuse(['accounts/']);
  await add('For the file');
  check('a lock with a KeePass file that cannot be saved locks', (await lock(false)) && (await heldFiles()) === 1);
  await page.reload();
  await page.waitForSelector('.door-card');
  await openFile();
  check('the change is in the file when it is next opened', (await seen(backIn)) && (await item('For the file').count()) === 1);
  await ok();
  check('and the sealed copy goes once it is saved', !!(await until(async () => (await heldFiles()) === 0)));
  await page.reload();
  await page.waitForSelector('.door-card');
}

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

  // The terminal app shares the door's file: a wait it begins holds here at once, and stays.
  const door = (retry_at, seen) =>
    page.evaluate(
      ([retry_at, seen]) =>
        new Promise((resolve) => {
          const request = indexedDB.open('wmpass', 1);
          request.onsuccess = () => {
            const settings = request.result.transaction('settings', 'readwrite').objectStore('settings');
            settings.get('door').onsuccess = (event) => {
              const now = JSON.parse(event.target.result);
              // As if a later save of every vault here had been opened before.
              if (seen) for (const name of Object.keys(now.seen)) now.seen[name] += seen;
              if (retry_at || seen) settings.put(JSON.stringify({ ...now, retry_at: retry_at || now.retry_at }), 'door');
              request.result.close();
              resolve(now.retry_at);
            };
          };
        }),
      [retry_at, seen],
    );
  await page.reload();
  await shut();
  await door(0, 100);
  await page.reload();
  await unlock();
  const older = page.getByText('This vault is an older copy');
  check('a vault file that went back in time is told of', await older.waitFor({ timeout: 8000 }).then(() => true, () => false));
  await dialog.getByRole('button', { name: 'OK', exact: true }).click();
  await page.reload();
  await unlock();
  await page.waitForTimeout(1000);
  check('once, not at every unlock', (await older.count()) === 0);
  await page.reload();
  await shut();
  await quick.waitFor();
  const until = Date.now() + HOUR;
  await door(until);
  await quick.click();
  check('a wait begun by another program holds at a door already open', (await page.getByText('Too many attempts').first().waitFor({ timeout: 8000 }).then(() => true, () => false)) && (await quick.isDisabled()));
  check('and is not written over', (await door()) === until);
  await page.clock.install({ time: Date.now() + 2 * HOUR });
  await page.reload();
  await unlock();
  await button('Settings').click();
  await button('Security').first().click();

  await row('Lock and refuse passwords now').locator('.hit').click();
  await button('Lock it').click();
  await shut();
  check('quick unlock is refused during a wait', await quick.isDisabled());
  await page.reload();
  await shut();
  await quick.waitFor();
  check('a reload does not end the wait', (await quick.isDisabled()) && (await page.getByText('Too many attempts').count()) === 1);
  // The hour passes.
  await page.clock.setSystemTime(Date.now() + 4 * HOUR);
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

