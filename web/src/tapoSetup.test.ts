import { describe, expect, it } from 'vitest'
import { setLang } from './i18n'
import { tapoGuide } from './tapoSetup'

describe('Tapo setup', () => {
  it('keeps unidentified addresses on the IP step and stops direct C410 setup', () => {
    const host = { 'x-tapo': 'host' }
    expect(tapoGuide(host, '')?.labels).toEqual({ host: 'IP address' })
    expect(tapoGuide(host, 'Device not identified')).toMatchObject({ retry: true, labels: { host: 'IP address' } })
    const blocked = tapoGuide(host, 'Direct setup is unavailable for Tapo C410')
    expect(blocked?.blocked).toBe(true)
    expect(blocked?.labels).toBeUndefined()
    expect(blocked?.link?.href).toBe('https://www.tp-link.com/us/support/faq/4465/')
    expect(tapoGuide({ 'x-tapo': 'camera' }, 'Direct setup is unavailable for Tapo C410')).toEqual(blocked)
  })

  it('distinguishes local camera, privacy and owner sign-in without masking transport failures', () => {
    const camera = tapoGuide({ 'x-tapo': 'camera' }, 'Camera sign-in refused')
    expect(camera?.labels).toEqual({ account: 'Camera username', password: 'Camera password' })
    expect(camera?.link?.href).toBe('https://www.tp-link.com/us/support/faq/2790/')
    expect(camera?.retry).toBe(true)
    expect(tapoGuide({ 'x-tapo': 'cloud' }, '')?.labels).toEqual({ cloud_password: 'Tapo cloud password' })
    const hub = tapoGuide({ 'x-tapo': 'hub' }, 'TP-Link sign-in refused')
    expect(hub?.heading).toBe('Hub sign-in refused')
    expect(hub?.path).toBe('Me → Third-Party Services → Third-Party Compatibility')
    expect(hub?.link?.href).toBe('https://www.tp-link.com/us/support/faq/4416/')
    expect(tapoGuide({ 'x-tapo': 'hub' }, 'Cannot reach the device')?.retry).toBe(false)
    expect(tapoGuide({ properties: { account: {} } }, '')).toBeNull()
  })

  it('translates the credential labels and refusal together', () => {
    setLang('it')
    try {
      expect(tapoGuide({ 'x-tapo': 'hub' }, 'TP-Link sign-in refused')).toMatchObject({
        heading: 'Accesso all’hub rifiutato', labels: { email: 'Email TP-Link' }, retry: true,
      })
    } finally {
      setLang('en')
    }
  })
})
