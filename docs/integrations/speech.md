# Speech recognition

Casona turns what you say into [voice commands](../using/voice.md) with a [Whisper](https://github.com/openai/whisper) server you run on another machine at home. Without one, typed commands still work.

- Casona sends the clip only to that server, over HTTPS on your LAN, and never saves the audio.
- Transcripts aren't written to the logs. Only the last 100 commands stay in memory.
- English and Italian, chosen automatically or fixed.

## 1. Run a speech server

Any server with these two routes works:

- `GET /health` answers `2xx` within 3 seconds.
- `POST /v1/audio/transcriptions` takes multipart `file` (16 kHz mono WAV), `language` (`auto`, `en` or `it`) and `response_format=verbose_json`, and answers JSON with `text` and `language` or `detected_language` within 10 seconds.

For example, [whisper.cpp](https://github.com/ggml-org/whisper.cpp)'s server, kept on loopback:

```sh
whisper-server -m models/ggml-small.bin -l auto --host 127.0.0.1 --port 8080 --inference-path /v1/audio/transcriptions
```

Put an HTTPS reverse proxy in front of it on the machine's LAN address that lets only Casona's IP reach those two routes and refuses the rest. With [Caddy](https://caddyserver.com):

```caddyfile
speech.example.com:8443 {
	tls /etc/speech/cert.pem /etc/speech/key.pem
	@casona {
		remote_ip 192.168.1.20
		path /health /v1/audio/transcriptions
	}
	handle @casona {
		reverse_proxy 127.0.0.1:8080
	}
	respond 403
}
```

Here `192.168.1.20` is Casona and `speech.example.com` is the name on the certificate. Never forward the port from your router.

Casona connects directly to the given IP, without DNS lookup or redirects, and checks the certificate against the name.

## 2. Connect it to Casona

Pick one.

### Paired link

Best for a server you control: Casona trusts only your own certificate authority and sends a secret token.

1. Make a private CA and issue the proxy a certificate for `speech.example.com`.
2. Make a token: `openssl rand -base64 32 | tr '+/' '-_' | tr -d '='`. Have the proxy require `Authorization: Bearer <token>` on both routes, for example by adding `header Authorization "Bearer <token>"` to the `@casona` matcher above.
3. On the Casona host, save `~/.config/casona/whisper/link.json`, with the folder `0700` and the file `0600`:

   ```json
   {
     "version": 1,
     "origin": "https://speech.example.com:8443",
     "ip": "192.168.1.30",
     "ca_pem": "-----BEGIN CERTIFICATE-----\n…\n-----END CERTIFICATE-----\n",
     "token": "<token>"
   }
   ```

   `origin` uses a name, not an IP; `ip` is the speech machine's private IPv4; `ca_pem` holds only the CA certificate.
4. In the install folder, run `./init.sh`, then `docker compose up -d core`.

![Recognition with a paired link: online, Test speech transcript and language choice](../images/speech-paired.webp)

**Settings > System > Recognition** then shows **Online**; only the language is editable there. If the link is later removed or invalid, speech goes offline. Backups never include the link.

### Manual

For a proxy with a certificate from a public CA, such as Let's Encrypt with a DNS challenge.

1. Open **Settings > System > Recognition**.
2. Enter **Speech server · HTTPS origin**, for example `https://speech.example.com:8443` (no path), and **LAN IP**, for example `192.168.1.30`. Tap **Next**.
3. Pick the language and tap **Save**.

![Recognition, manual step 1: HTTPS origin and LAN IP](../images/speech-manual.webp)

After restoring a backup, Recognition shows **Restored · Save to approve**: Casona doesn't contact the server until an admin saves again.

## Language

**Auto-detect** (default) accepts English or Italian, and treats any other detected language as English. **Always English** or **Always Italiano** skips detection. This is separate from the interface language.

## Test speech

On the Recognition page, hold **Hold to test**, speak, then release. Casona shows the transcript and language and runs nothing. A table shows speech, routing and validation timings.
