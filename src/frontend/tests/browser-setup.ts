import { beforeEach, inject } from 'vitest'

beforeEach(() => {
  localStorage.setItem('gameserver_session', inject('authCookie'))
})