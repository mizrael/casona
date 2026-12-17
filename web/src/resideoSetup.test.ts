import { describe, expect, it } from 'vitest'
import { resideoBlocked, resideoMethods, resideoSignIn } from './resideoSetup'

const callback = encodeURIComponent('https://login.resideo.com/ios/com.resideo.firstalert/callback')

describe('Resideo setup', () => {
  it('offers email first, and the browser first once Resideo blocks the direct sign-in', () => {
    expect(resideoMethods('').map((m) => m.method)).toEqual(['password', 'browser', 'token'])
    const captcha = 'Resideo asked for a CAPTCHA: sign in with your browser'
    expect(resideoMethods(captcha).map((m) => [m.method, m.first])).toEqual([['browser', true], ['token', false], ['password', false]])
    expect(resideoBlocked(captcha)).toBe('Resideo asked for a CAPTCHA')
    expect(resideoBlocked('Sign-in refused: wrong email or password')).toBeNull()
  })

  it('links only to an https authorize page that returns to its own callback', () => {
    const good = `https://login.resideo.com/authorize?client_id=x&redirect_uri=${callback}&state=s`
    expect(resideoSignIn({ 'x-sign-in': good })).toBe(good)
    expect(resideoSignIn({ 'x-sign-in': good.replace('https:', 'http:') })).toBeNull()
    expect(resideoSignIn({ 'x-sign-in': good.replace('login.resideo.com/authorize', 'evil.test/authorize') })).toBeNull()
    expect(resideoSignIn({ 'x-sign-in': good.replace('/authorize', '/other') })).toBeNull()
    expect(resideoSignIn({ 'x-sign-in': 'javascript:alert(1)' })).toBeNull()
    const other = 'https://evil.test/authorize?redirect_uri=' + encodeURIComponent('https://evil.test/ios/com.resideo.firstalert/callback')
    expect(resideoSignIn({ 'x-sign-in': other })).toBeNull()
    expect(resideoSignIn({ 'x-sign-in': `${good}&redirect_uri=${callback}` })).toBeNull()
    expect(resideoSignIn({})).toBeNull()
  })
})
