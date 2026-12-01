// Bytes for the deck's exports, uploads and share frames: a URL's bytes as a Blob and a Blob as
// base64 text.

/**
 * The bytes at `url` as a Blob. A data: URL is decoded here, because the page's content security
 * policy refuses fetch() of data: URLs; any other URL (a file the host serves) is fetched.
 */
export async function blobOf(url) {
  // RFC 2397: a media type that may carry ;name=value parameters, then an optional ;base64
  const data = /^data:([^,]*?)(;base64)?,(.*)$/s.exec(url);
  if (!data) return (await fetch(url)).blob();
  const [, type, base64, payload] = data,
    bytes = base64
      ? Uint8Array.from(atob(payload), (c) => c.charCodeAt(0))
      : new TextEncoder().encode(decodeURIComponent(payload));
  return new Blob([bytes], { type: type || "text/plain" });
}

/**
 * The page's main token (from `?token=`); authorises every API call and the socket. Never put it
 * in an iframe URL.
 */

/** The bytes of a Blob as base64 text, in chunks the call stack can take. */
export async function base64Of(blob) {
  const bytes = new Uint8Array(await blob.arrayBuffer()),
    CHUNK = 0x8000;
  let binary = "";
  for (let i = 0; i < bytes.length; i += CHUNK)
    binary += String.fromCharCode(...bytes.subarray(i, i + CHUNK));
  return btoa(binary);
}
