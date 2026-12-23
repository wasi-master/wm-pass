// Items in the open web vault: the editor, choosing several, merging, searching, suggested tags
// and the narrow window. The screens are the ones the desktop app and the extension show too.
import { join } from 'node:path';

export async function items({ page, check, password, shots }) {
  const shot = (name) => (shots ? page.screenshot({ path: join(shots, `${name}.png`) }) : null);
  const button = (name, exact = true) => page.getByRole('button', { name, exact });
  const rows = page.locator('[role=listbox] [role=option]');
  const titles = () => rows.locator('.title').allTextContents();
  const search = page.getByLabel('Search', { exact: true });
  const detail = page.locator('.detail-body');
  const seen = (locator, timeout = 5000) => locator.first().waitFor({ timeout }).then(() => true, () => false);
  /** Waits for something read from the page to come out right, and returns the last thing read. */
  const until = async (read, good, ms = 5000) => {
    const end = Date.now() + ms;
    for (;;) {
      const value = await read();
      if (good(value) || Date.now() > end) return value;
      await page.waitForTimeout(80);
    }
  };
  const same = (want) => (got) => JSON.stringify(got) === JSON.stringify(want);
  const place = async (name) => {
    await page.locator('.sidebar .side-item', { hasText: name }).first().click();
  };
  const addLogin = async (name, fill = async () => {}) => {
    await button('Add an item').click();
    await page.getByRole('menuitem', { name: 'Login', exact: true }).click();
    // The editor puts the cursor in the name a moment after it opens.
    await page.waitForFunction(() => document.activeElement?.getAttribute('aria-label') === 'Name');
    await page.getByLabel('Name', { exact: true }).fill(name);
    await fill();
    await button('Save').click();
    await detail.getByText(name, { exact: true }).first().waitFor({ timeout: 8000 });
  };
  const unfold = async (title) => {
    const fold = page.locator('button[aria-expanded]', { hasText: title }).first();
    if ((await fold.getAttribute('aria-expanded')) === 'false') await fold.click();
  };
  const settings = async (hub, name) => {
    await button('Settings').click();
    await button(hub).first().click();
    if (name) await page.locator('.settings-pane').getByRole('button', { name }).first().click();
  };
  const attach = async (name) => {
    await unfold('Files, links and reminder');
    const chooser = page.waitForEvent('filechooser');
    await button('Attach a file').click();
    await (await chooser).setFiles({ name, mimeType: 'text/plain', buffer: Buffer.from('one two') });
    await page.getByText(name).first().waitFor();
  };
  /** Every key and value the site stores, by store. */
  const stored = () =>
    page.evaluate(async () => {
      const db = await new Promise((resolve, reject) => {
        const request = indexedDB.open('wmpass', 1);
        request.onsuccess = () => resolve(request.result);
        request.onerror = () => reject(request.error);
      });
      const all = (request) => new Promise((resolve) => (request.onsuccess = () => resolve(request.result)));
      const text = (value) => (typeof value === 'string' ? value : value instanceof Uint8Array || value instanceof ArrayBuffer ? new TextDecoder().decode(value) : JSON.stringify(value));
      const out = {};
      for (const name of db.objectStoreNames) {
        const store = db.transaction(name, 'readonly').objectStore(name);
        const [keys, values] = await Promise.all([all(store.getAllKeys()), all(store.getAll())]);
        out[name] = keys.map((key, i) => ({ key: String(key), text: text(values[i]) }));
      }
      db.close();
      return out;
    });
  const attachmentFiles = async () => (await stored()).files.filter((file) => file.key.startsWith('blobs/')).length;
  const back = () => button('Back to the vault').click();

  // The passkey tests end in Settings or at the list, depending on where the vault was left.
  if (await button('Back to the vault').isVisible().catch(() => false)) await back();
  await place('All items');

  // ---- the editor ----

  await addLogin('Alpha', async () => {
    await page.getByLabel('Username', { exact: true }).fill('ann@example.com');
    await unfold('More fields');
    await button('Add a field').click();
    await page.getByPlaceholder('Value').fill('4417');
    await button('Save').click();
    check('a field without a name stops the save and says why', await seen(page.getByText('Give this field a name.')));
    await page.getByPlaceholder('Name', { exact: true }).last().fill('Branch');
    await unfold('Security questions');
    await button('Add a question').click();
    await page.getByPlaceholder('Question').fill('First pet');
    await page.getByPlaceholder('Answer').fill('Rex');
    await attach('codes.txt');
  });
  check('a save that was stopped does not leave a second item', same(['Alpha'])(await titles()), (await titles()).join(', '));
  check('a new item keeps its field, question and file', (await seen(detail.getByText('Branch'))) && (await seen(detail.getByText('First pet'))) && (await seen(detail.getByText('codes.txt'))));
  await shot('item-saved');

  await button('Edit').click();
  await unfold('More fields');
  await unfold('Security questions');
  await page.locator('input[placeholder="Name"]').last().fill('Branch code');
  await page.getByPlaceholder('Question').fill('First dog');
  await button('Save').click();
  check('a field and a question can be reworded without typing their values again', (await seen(detail.getByText('Branch code'))) && (await seen(detail.getByText('First dog'))) && (await seen(detail.getByText('4417'))));

  // ---- searching ----

  await addLogin('Bank of Ann');
  await addLogin('Another Bank');
  await addLogin('github.com');
  await search.fill('bank');
  const best = await until(titles, (t) => t.length === 2);
  check('the best match comes first', same(['Bank of Ann', 'Another Bank'])(best), best.join(', '));
  await rows.first().click();
  await search.fill('tag:nothing');
  check('a filter that finds nothing does not offer to add it', (await seen(page.getByText('Nothing matches'))) && !(await button('Add it as a login').isVisible()));
  await search.fill('zebra');
  check('a name that finds nothing does', await seen(button('Add it as a login')));
  await search.fill('');
  const starters = page.getByRole('group', { name: 'Search suggestions' });
  check('the empty search box offers what led to an item', await seen(starters.getByRole('button', { name: 'bank', exact: true })));
  check('and what was opened lately', await seen(starters.getByRole('button', { name: 'Bank of Ann' })));
  await shot('search-start');
  const kept = await stored();
  check('searches are not kept outside the vault', kept.settings.length > 0 && !kept.settings.some((row) => /search\.recent|"bank"/.test(row.text)));
  await starters.getByRole('button', { name: 'bank', exact: true }).click();
  check('one of them searches again', same(['Bank of Ann', 'Another Bank'])(await until(titles, (t) => t.length === 2)));
  await button('Clear search').click();
  await page.keyboard.press('Escape');

  // Kept in the vault: there after a lock and a reload.
  await page.waitForTimeout(1500);
  await page.reload();
  await page.locator('input[type=password]').first().fill(password);
  await page.keyboard.press('Enter');
  await page.waitForFunction(() => !document.querySelector('.door-card'), null, { timeout: 60_000 });
  await button('Not now').click({ timeout: 2000 }).catch(() => {});
  await search.click();
  check('recent searches are there after unlocking again', await seen(starters.getByRole('button', { name: 'bank', exact: true })));
  await page.keyboard.press('Escape');

  // ---- merging ----

  await addLogin('Alpha two', async () => {
    await page.getByLabel('Username', { exact: true }).fill('ann.other');
    await attach('spare.txt');
  });
  await rows.filter({ hasText: 'Alpha two' }).click();
  await rows.filter({ hasText: 'ann@example.com' }).click({ modifiers: ['ControlOrMeta'] });
  await button('Merge into one').click();
  const dialog = page.getByRole('dialog');
  await dialog.getByRole('radio', { name: /^Alpha\./ }).first().click();
  await shot('merge');
  await dialog.getByRole('switch', { name: /Keep the other too/ }).first().click();
  await dialog.getByRole('button', { name: 'Merge into Alpha', exact: true }).click();
  check('two items merge into the one chosen', (await seen(page.getByText('The other one is in the trash.'))) && (await seen(detail.getByText('ann.other'))) && (await seen(detail.getByText('ann@example.com'))));
  check('and the other leaves the list', !(await until(titles, (t) => !t.includes('Alpha two'))).includes('Alpha two'));

  // ---- the trash ----

  for (const name of ['Spare one', 'Spare two', 'Spare three']) await addLogin(name);
  await search.fill('spare');
  await until(titles, (t) => t.length === 3);
  await rows.first().click();
  await page.locator('[role=listbox]').focus();
  await page.keyboard.press('ControlOrMeta+a');
  check('Ctrl+A chooses the whole list', await seen(page.getByRole('heading', { name: '3 selected' })));
  await button('Move to trash').click();
  await search.fill('');
  await page.keyboard.press('Escape');
  await place('Trash');
  await until(titles, (t) => t.length === 4);
  await page.locator('[role=listbox]').focus();
  await page.keyboard.press('ControlOrMeta+a');
  for (const name of ['Alpha two', 'Spare one']) await rows.filter({ hasText: name }).click({ modifiers: ['ControlOrMeta'] });
  await button('Delete for good').click();
  await dialog.getByRole('button', { name: 'Cancel' }).click();
  check('deleting for good asks first', (await titles()).length === 4);
  await button('Delete for good').click();
  await dialog.getByRole('button', { name: 'Delete for good' }).click();
  const left = await until(titles, (t) => t.length === 2);
  check('only the chosen ones are deleted for good', same(['Alpha two', 'Spare one'])([...left].sort()), left.join(', '));
  // Files merged into one item are shared with the ones in the trash until those are gone.
  await button('Empty').click();
  await dialog.getByRole('button', { name: 'Delete them for good' }).click();
  await until(titles, (t) => t.length === 0);
  await page.waitForTimeout(1500);
  check('a file merged into the one that stayed outlives the one in the trash', (await attachmentFiles()) === 2, `${await attachmentFiles()} files`);
  await place('All items');
  await rows.filter({ hasText: 'ann@example.com' }).click();
  await button('More').click();
  await page.getByRole('menuitem', { name: 'Move to trash' }).click();
  await place('Trash');
  await until(titles, (t) => t.length === 1);
  await button('Empty').click();
  await dialog.getByRole('button', { name: 'Delete them for good' }).click();
  check('files nothing lists any more are deleted', (await until(attachmentFiles, (n) => n === 0)) === 0);

  // ---- suggested tags ----

  const autoTag = page.getByRole('switch', { name: 'Tag new items' });
  await settings('Adding and editing', /^Editor/);
  check('guesses are offered beside tagging, and off', (await page.getByRole('switch', { name: 'Use guesses too' }).getAttribute('aria-checked')) === 'false');
  await autoTag.click();
  check('and hidden with it', (await page.getByRole('switch', { name: 'Use guesses too' }).count()) === 0);
  await back();
  await place('All items');
  await addLogin('gitlab.com');
  await settings('Adding and editing', /^Editor/);
  await page.getByRole('button', { name: /^Add suggested tags/ }).click();
  const add = page.getByRole('button', { name: /^Add \d+ tags? to \d+ items?$/ });
  check('suggested tags are offered for what is in the vault', await seen(add));
  await shot('suggested-tags');
  await add.click();
  check('adding them says how many items got one', await seen(page.getByText(/^Tagged \d+ items?$/)));
  check('and leaves nothing to add', await seen(page.getByText(/Every item already has|Nothing from these sources/)));
  await page.locator('.toast', { hasText: 'Tagged' }).getByRole('button', { name: 'Undo' }).click();
  check('undo brings the suggestions back', await seen(add));

  // ---- codes that count ----

  // The test key of RFC 4226: 755224, 287082, 359152 are its first codes.
  await page.context().grantPermissions(['clipboard-read', 'clipboard-write']);
  const clipboard = () => page.evaluate(() => navigator.clipboard.readText());
  await back();
  await place('All items');
  await addLogin('Counter', async () => {
    await unfold('One-time code');
    await page.getByLabel('Setup key or otpauth link').fill('otpauth://hotp/Counter:ann?secret=GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ&counter=0');
  });
  await place('Codes');
  const code = page.locator('.code-row', { hasText: 'Counter' });
  await code.getByRole('button', { name: 'Show the next code' }).click();
  const shownCode = (await code.locator('.code-value').first().textContent({ timeout: 5000 })).replace(/\s/g, '');
  await code.click();
  check('copying a shown counter code copies that very code', (await until(clipboard, (t) => t === shownCode)) === shownCode, `${await clipboard()} for ${shownCode}`);
  await code.click();
  await page.waitForTimeout(300);
  check('and copying it again takes no other', (await clipboard()) === shownCode);
  await place('All items');
  await place('Codes');
  check('the code is off the screen once the page is left', await seen(code.getByRole('button', { name: 'Show the next code' })));
  await code.getByRole('button', { name: 'Show the next code' }).click();
  const after = (await code.locator('.code-value').first().textContent({ timeout: 5000 })).replace(/\s/g, '');
  const series = ['755224', '287082', '359152', '969429', '338314', '254676'];
  check('the next one follows it', series.includes(shownCode) && after === series[series.indexOf(shownCode) + 1], `${shownCode}, ${after}`);
  // With a click that copies, a double-click asks three times over. It is one code all the same.
  const clicks = async (choice) => {
    await settings('Appearance', /^Vault list/);
    await page.getByRole('combobox', { name: 'Click', exact: true }).selectOption({ label: choice });
    await back();
    await place('All items');
  };
  await clicks('Copy password');
  await rows.filter({ hasText: 'Counter' }).dblclick();
  const doubled = await until(clipboard, (t) => series.includes(t) && t !== shownCode);
  await page.waitForTimeout(1200);
  check('a double-click uses up one code', doubled === series[series.indexOf(after) + 1] && (await clipboard()) === doubled, `${after}, ${doubled}, ${await clipboard()}`);
  // On a full disk the counter cannot be kept, so the code is not simply called copied.
  await page.evaluate(() => {
    const put = (IDBObjectStore.prototype.realPut = IDBObjectStore.prototype.put);
    IDBObjectStore.prototype.put = function (value, key) {
      if (String(key).startsWith('vaults/')) throw new DOMException('no space is left.', 'QuotaExceededError');
      return put.call(this, value, key);
    };
  });
  await rows.filter({ hasText: 'Counter' }).click();
  check('a counter that could not be saved is told', await seen(page.getByText('The code is copied, but it may come up again: the vault could not be saved. No space is left.')));
  await page.evaluate(() => (IDBObjectStore.prototype.put = IDBObjectStore.prototype.realPut));
  await clicks('Open');
  await place('Codes');

  // ---- where the app opens ----

  const unlockAgain = async () => {
    await page.waitForTimeout(1500);
    await page.reload();
    await page.locator('input[type=password]').first().fill(password);
    await page.keyboard.press('Enter');
    await page.waitForFunction(() => !document.querySelector('.door-card'), null, { timeout: 60_000 });
    await button('Not now').click({ timeout: 1500 }).catch(() => {});
  };
  await settings('Appearance', /^Sidebar/);
  await button('Last page used').click();
  await back();
  check('Settings gives the page it was opened from back', await seen(code));
  await unlockAgain();
  check('the app opens on the page used last', await seen(code, 8000));

  // ---- fixing things from Health ----

  await place('All items');
  const shared = crypto.randomUUID();
  for (const [name, user] of [['Shop', 'ann@example.com'], ['Shop account', 'ann']]) {
    await addLogin(name, async () => {
      await page.getByLabel('Username', { exact: true }).fill(user);
      await page.getByLabel('Password', { exact: true }).fill(shared);
      await page.getByPlaceholder('example.com').first().fill('http://shop.example');
    });
  }
  await place('Health');
  const pane = page.locator('.settings-pane');
  await unfold('Maybe the same account');
  check('two logins that look like one account are offered for merging', await seen(pane.getByRole('button', { name: 'Merge Shop and Shop account' }).or(pane.getByRole('button', { name: 'Merge Shop account and Shop' }))));
  await shot('health');
  await unfold('Unencrypted sites');
  const shopRow = pane.locator('button.row', { hasText: 'Shop account' });
  await shopRow.first().click();
  await shot('health-dialog');
  await dialog.getByRole('button', { name: /^Switch the address to https/ }).click();
  check('an address moves to https from Health', await seen(page.getByText('The address now uses https.')));
  check('and only the other is left to fix', await seen(pane.getByRole('button', { name: /^Unencrypted sites, 1/ })));
  await unfold('Used more than once');
  await shopRow.first().click();
  await dialog.getByRole('button', { name: /^Set a new password/ }).click();
  await dialog.getByRole('button', { name: 'Save', exact: true }).click();
  check('a new password is saved from Health', await seen(page.getByText(/^New password saved/)));
  check('so the two no longer share one', (await until(() => pane.getByRole('button', { name: /^Used more than once/ }).count(), (n) => n === 0)) === 0);
  // Shown to choose between them, their passwords hide themselves again, sooner here than the 45 seconds.
  await page.evaluate(() => {
    const real = window.setTimeout;
    window.setTimeout = (run, ms, ...rest) => real(run, ms === 45_000 ? 800 : ms, ...rest);
  });
  await place('All items');
  await page.locator('button.row[aria-expanded]', { hasText: '2 accounts' }).filter({ hasText: /shop/i }).click();
  const shops = rows.filter({ hasText: 'Shop' });
  await shops.first().click();
  await shops.last().click({ modifiers: ['ControlOrMeta'] });
  await button('Merge into one').click();
  await dialog.getByRole('button', { name: 'Show', exact: true }).first().click();
  check('a password shown while merging can be read', await seen(dialog.getByRole('button', { name: 'Hide', exact: true })));
  check('and hides itself after a while', (await until(() => dialog.getByRole('button', { name: 'Hide', exact: true }).count(), (n) => n === 0)) === 0);
  await dialog.getByRole('button', { name: 'Cancel' }).click();
  await rows.first().click();

  // ---- the generator ----

  await place('Generator');
  await button('Lock pattern').click();
  check('the generator draws a lock pattern', await seen(page.locator('svg[aria-label*="attern"]')));
  await shot('lock-pattern');

  // ---- finding a setting by the guide's words ----

  await button('Settings').click();
  await page.getByPlaceholder('Search settings and the guide').fill('nas');
  check('settings are found by the words the guide has for them', await seen(page.getByRole('button', { name: /^Leave out local addresses/ })));
  await page.getByPlaceholder('Search settings and the guide').fill('screenshots');
  await page.waitForTimeout(200);
  check('what a web page cannot do is not offered', (await page.getByRole('button', { name: /^Block screenshots/ }).count()) === 0);
  await page.getByPlaceholder('Search settings and the guide').fill('');

  // ---- settings with no limit ----

  await button('Trash').first().click();
  const keepFor = page.getByRole('combobox', { name: 'Keep deleted items for' });
  check('the trash can be kept until it is emptied', (await keepFor.locator('option').allTextContents()).at(-1)?.trim() === 'Until I empty it', (await keepFor.locator('option').allTextContents()).join(', '));
  await back();
  await place('All items');

  // ---- the grid ----

  await button('Sort and layout').click();
  await page.getByRole('menuitem', { name: 'Grid' }).click();
  await page.locator('.grid .card', { hasText: 'gitlab.com' }).hover();
  await shot('grid');
  await button('Sort and layout').click();
  await page.getByRole('menuitem', { name: 'List', exact: true }).click();

  // ---- a narrow window ----

  await page.setViewportSize({ width: 390, height: 760 });
  await button('Sections').click();
  const drawer = page.locator('.drawer');
  check('a narrow window opens the sidebar over the list', await seen(drawer));
  await page.waitForTimeout(250);
  await shot('narrow-drawer');
  await page.keyboard.press('Escape');
  check('Escape closes it', (await until(() => drawer.count(), (n) => n === 0)) === 0);
  await button('Sections').click();
  await drawer.getByText('Trash', { exact: true }).click();
  check('it leads to the trash, and the list says so', (await seen(page.getByRole('heading', { name: 'Trash' }))) && (await drawer.count()) === 0);
  await button('Sections').click();
  await drawer.getByText('All items', { exact: true }).click();
  await until(titles, (t) => t.length > 1);
  await rows.first().click({ button: 'right' });
  await page.getByRole('menuitem', { name: 'Select', exact: true }).click();
  await rows.nth(1).click();
  check('several can be chosen without a keyboard', await seen(page.getByRole('heading', { name: '2 selected' })));
  await shot('narrow-select');
  await button('Stop selecting').click();
  await page.setViewportSize({ width: 1100, height: 760 });
}
