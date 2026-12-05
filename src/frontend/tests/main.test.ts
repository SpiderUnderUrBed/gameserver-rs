import { expect, test } from 'vitest'
import { fileBrowserStore } from '../src/lib/stores/fileBrowserStore.svelte'
import { userStore } from '../src/lib/stores/usersStore.svelte'


test('fetches the users', async () => {
  await expect(userStore.fetchUsers()).resolves.not.toThrow();

  console.log(await userStore.getOwnUser());
  await expect(userStore.getOwnUser()).resolves.toBeDefined();

})

test('fetches files into the store', async () => {
  await fileBrowserStore.fetchFiles("/")

  expect(fileBrowserStore.loading).toBe(false)
  expect(fileBrowserStore.error).toBeNull()
})