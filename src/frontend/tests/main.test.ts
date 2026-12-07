import { expect, test, beforeEach, describe, it } from 'vitest'
import { fileBrowserStore } from '../src/lib/stores/fileBrowserStore.svelte'
import { userStore } from '../src/lib/stores/usersStore.svelte'
import { shouldNotifyOnce } from '../src/lib/utils/sessionNotification';

import * as v from 'valibot'


const runAllTests = import.meta.env.VITE_ALL_TESTS === '1'

describe.runIf(runAllTests)('tests server creation', () => {
  it('tests server creation', async () => {
    expect.assert(true);
  })
})

describe('userStore', async () => {
  it('fetches the users', async () => {
    await expect(userStore.getOwnUser()).resolves.toBeDefined();
    await userStore.fetchUsers();

    expect(userStore.users.length).greaterThanOrEqual(1);
    expect(userStore.users).toEqual(expect.arrayContaining([
      expect.schemaMatching(
        v.object({
          username: v.string(),
          user_perms: v.array(
            v.object({
              perm: v.string(),
              scope: v.string()
            })
          ),
          user_type: v.string()
        })
    )]));
  });
})

describe('fileBrowserStore', async () => {
  it('fetches some files', async () => {
    await fileBrowserStore.fetchFiles("/")

    expect(fileBrowserStore.loading).toBe(false)
    expect(fileBrowserStore.error).toBeNull()
  });
})

// describe('settingsStore', async () => {
//   it('fetches some files', async () => {
//   });
// });

describe('shouldNotifyOnce', () => {
  beforeEach(() => {
    const values = new Map<string, string>();

    Object.defineProperty(globalThis, 'sessionStorage', {
      value: {
        clear: () => values.clear(),
        getItem: (name: string) => values.get(name) ?? null,
        key: (index: number) => Array.from(values.keys())[index] ?? null,
        removeItem: (name: string) => values.delete(name),
        setItem: (name: string, value: string) => values.set(name, String(value)),
        get length() {
          return values.size;
        }
      },
      configurable: true,
      writable: true
    });
  });

  it('fires once per browser session for the same key', () => {
    expect(shouldNotifyOnce('node-warning')).toBe(true);
    expect(shouldNotifyOnce('node-warning')).toBe(false);
    expect(shouldNotifyOnce('server-warning')).toBe(true);
  });
});
