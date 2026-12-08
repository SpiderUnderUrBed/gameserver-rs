import { beforeEach, inject } from 'vitest'

beforeEach(() => {
  for (const c of inject('authCookie').split('; ')) {
    document.cookie = `${c}; path=/`
  }
})