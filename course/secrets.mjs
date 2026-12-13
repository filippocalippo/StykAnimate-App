// Secrets stay server-side. The database never contains a password or a usable bearer token.
const encoder = new TextEncoder();
const encode = data => btoa(String.fromCharCode(...new Uint8Array(data))).replaceAll('+','-').replaceAll('/','_').replaceAll('=','');
export const random = (length = 32) => encode(crypto.getRandomValues(new Uint8Array(length)));
export const hash = async text => encode(await crypto.subtle.digest('SHA-256', encoder.encode(text)));
export async function verifier(pepper, password, salt) {
  // workerd bounds PBKDF2 to 100,000 iterations. Use unique salts, generated
  // high-entropy passwords, and a separate HMAC key never stored in D1.
  if (!pepper || pepper.length < 32) throw new Error('Missing course secret');
  const hmac = await crypto.subtle.importKey('raw', encoder.encode(pepper), {name:'HMAC', hash:'SHA-256'}, false, ['sign']);
  const secret = await crypto.subtle.sign('HMAC', hmac, encoder.encode(password));
  const key = await crypto.subtle.importKey('raw', secret, 'PBKDF2', false, ['deriveBits']);
  return encode(await crypto.subtle.deriveBits({name:'PBKDF2', hash:'SHA-256', salt:encoder.encode(salt), iterations:100000}, key, 256));
}
export function matches(left, right) {
  if (left.length !== right.length) return false;
  return crypto.subtle.timingSafeEqual(encoder.encode(left),encoder.encode(right));
}
export async function recoveryKey(pepper, id){
  const k=await crypto.subtle.importKey('raw',encoder.encode(pepper),{name:'HMAC', hash:'SHA-256'},false,['sign']);
  return encode(await crypto.subtle.sign('HMAC',k,encoder.encode('styk/v1/sealed/'+id)));
}
