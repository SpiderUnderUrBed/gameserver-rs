import { TestProject } from "vitest/node";

export default async function setup({ provide }: TestProject) {
    const resp = await fetch('http://localhost:8083/api/signin', {
    method: 'POST',
    headers: { 'Content-Type': 'application/x-www-form-urlencoded' },
    body: new URLSearchParams({ user: 'testing', password: 'test' }),
    });

    const setCookies = resp.headers.getSetCookie();   
    const cookie = setCookies.map((c) => c.split(';')[0]).join('; ');

    provide('authCookie', cookie)
}

declare module 'vitest' {
  export interface ProvidedContext {
    authCookie: string
  }
}