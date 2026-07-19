import { api } from './client'

type CredentialDescriptorJson = Omit<PublicKeyCredentialDescriptor, 'id'> & { id: string }
type CreationOptionsJson = Omit<
  PublicKeyCredentialCreationOptions,
  'challenge' | 'user' | 'excludeCredentials'
> & {
  challenge: string
  user: Omit<PublicKeyCredentialUserEntity, 'id'> & { id: string }
  excludeCredentials?: CredentialDescriptorJson[]
}
type RequestOptionsJson = Omit<
  PublicKeyCredentialRequestOptions,
  'challenge' | 'allowCredentials'
> & {
  challenge: string
  allowCredentials?: CredentialDescriptorJson[]
}

interface ChallengeResponse<T> {
  challenge_id: string
  options: { publicKey: T }
}

export interface PasskeyStatus {
  enabled: boolean
  available: boolean
}

export interface PasskeyCredential {
  id: string
  name: string
  created_at: string
  last_used_at: string | null
}

export interface PasskeyOverview {
  enabled: boolean
  origin: string | null
  rp_id: string | null
  credentials: PasskeyCredential[]
}

interface SessionResponse {
  token: string
  username: string
}

export function browserSupportsPasskeys() {
  return window.isSecureContext && 'PublicKeyCredential' in window && Boolean(navigator.credentials)
}

export async function registerPasskey(name: string) {
  ensureBrowserSupport()
  const challenge = await api<ChallengeResponse<CreationOptionsJson>>(
    '/api/auth/passkeys/registration/start',
    {
      method: 'POST',
      body: JSON.stringify({ name }),
    },
  )
  const created = await navigator.credentials.create({
    publicKey: creationOptionsFromJson(challenge.options.publicKey),
  })
  if (!(created instanceof PublicKeyCredential)) throw new Error('浏览器未返回有效的 Passkey 凭据')
  const response = created.response
  if (!(response instanceof AuthenticatorAttestationResponse)) {
    throw new Error('浏览器未返回有效的 Passkey 注册响应')
  }
  return api<PasskeyCredential>('/api/auth/passkeys/registration/finish', {
    method: 'POST',
    body: JSON.stringify({
      challenge_id: challenge.challenge_id,
      credential: {
        id: created.id,
        rawId: encodeBase64Url(created.rawId),
        response: {
          attestationObject: encodeBase64Url(response.attestationObject),
          clientDataJSON: encodeBase64Url(response.clientDataJSON),
          transports: response.getTransports?.() ?? [],
        },
        type: created.type,
        extensions: created.getClientExtensionResults(),
      },
    }),
  })
}

export async function authenticateWithPasskey() {
  ensureBrowserSupport()
  const challenge = await api<ChallengeResponse<RequestOptionsJson>>(
    '/api/auth/passkeys/authentication/start',
    { method: 'POST' },
  )
  const requested = await navigator.credentials.get({
    publicKey: requestOptionsFromJson(challenge.options.publicKey),
  })
  if (!(requested instanceof PublicKeyCredential)) throw new Error('浏览器未返回有效的 Passkey 凭据')
  const response = requested.response
  if (!(response instanceof AuthenticatorAssertionResponse)) {
    throw new Error('浏览器未返回有效的 Passkey 登录响应')
  }
  return api<SessionResponse>('/api/auth/passkeys/authentication/finish', {
    method: 'POST',
    body: JSON.stringify({
      challenge_id: challenge.challenge_id,
      credential: {
        id: requested.id,
        rawId: encodeBase64Url(requested.rawId),
        response: {
          authenticatorData: encodeBase64Url(response.authenticatorData),
          clientDataJSON: encodeBase64Url(response.clientDataJSON),
          signature: encodeBase64Url(response.signature),
          userHandle: response.userHandle ? encodeBase64Url(response.userHandle) : null,
        },
        type: requested.type,
        extensions: requested.getClientExtensionResults(),
      },
    }),
  })
}

export function passkeyErrorMessage(error: unknown, fallback: string) {
  if (error instanceof DOMException) {
    if (error.name === 'NotAllowedError') return '操作已取消或等待验证超时'
    if (error.name === 'InvalidStateError') return '这个 Passkey 已经注册'
    if (error.name === 'SecurityError') return '当前域名或 HTTPS 配置与 Passkey 设置不匹配'
  }
  return error instanceof Error ? error.message : fallback
}

function creationOptionsFromJson(options: CreationOptionsJson): PublicKeyCredentialCreationOptions {
  return {
    ...options,
    challenge: decodeBase64Url(options.challenge),
    user: { ...options.user, id: decodeBase64Url(options.user.id) },
    excludeCredentials: options.excludeCredentials?.map(credentialDescriptorFromJson),
  }
}

function requestOptionsFromJson(options: RequestOptionsJson): PublicKeyCredentialRequestOptions {
  return {
    ...options,
    challenge: decodeBase64Url(options.challenge),
    allowCredentials: options.allowCredentials?.map(credentialDescriptorFromJson),
  }
}

function credentialDescriptorFromJson(
  descriptor: CredentialDescriptorJson,
): PublicKeyCredentialDescriptor {
  return { ...descriptor, id: decodeBase64Url(descriptor.id) }
}

function decodeBase64Url(value: string) {
  const normalized = value.replaceAll('-', '+').replaceAll('_', '/')
  const padded = normalized.padEnd(Math.ceil(normalized.length / 4) * 4, '=')
  const bytes = Uint8Array.from(atob(padded), (character) => character.charCodeAt(0))
  return bytes.buffer
}

function encodeBase64Url(value: ArrayBuffer) {
  const bytes = new Uint8Array(value)
  let binary = ''
  for (const byte of bytes) binary += String.fromCharCode(byte)
  return btoa(binary).replaceAll('+', '-').replaceAll('/', '_').replaceAll('=', '')
}

function ensureBrowserSupport() {
  if (!browserSupportsPasskeys()) {
    throw new Error('当前浏览器或访问方式不支持 Passkey，请确认使用 HTTPS')
  }
}
