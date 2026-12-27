import type { ImageInput } from "@/lib/types";

const MAX_SIDE = 2000;
const MAX_BYTES = 5 * 1024 * 1024;
const ACCEPTED = ["image/png", "image/jpeg", "image/gif", "image/webp"];

function toBase64(buf: ArrayBuffer): string {
  let binary = "";
  const bytes = new Uint8Array(buf);
  const chunk = 0x8000;
  for (let i = 0; i < bytes.length; i += chunk) binary += String.fromCharCode(...bytes.subarray(i, i + chunk));
  return btoa(binary);
}

/**
 * Prepares an image for Codex: anything large (or not PNG/JPEG/GIF/WebP, e.g. HEIC) is
 * re-encoded to fit 2000 px and 5 MB.
 */
export async function prepareImage(file: File): Promise<ImageInput> {
  const bitmap = await createImageBitmap(file).catch(() => {
    throw new Error(`${file.name || "This image"} can't be read. Use PNG, JPEG, GIF or WebP.`);
  });
  const canvas = document.createElement("canvas");
  try {
    if (ACCEPTED.includes(file.type) && file.size <= MAX_BYTES && bitmap.width <= MAX_SIDE && bitmap.height <= MAX_SIDE) {
      return { mediaType: file.type, data: toBase64(await file.arrayBuffer()) };
    }
    const scale = Math.min(1, MAX_SIDE / Math.max(bitmap.width, bitmap.height));
    canvas.width = Math.max(1, Math.round(bitmap.width * scale));
    canvas.height = Math.max(1, Math.round(bitmap.height * scale));
    const context = canvas.getContext("2d");
    if (!context) throw new Error("Unable to resize this image.");
    context.drawImage(bitmap, 0, 0, canvas.width, canvas.height);
  } finally {
    bitmap.close();
  }
  for (const quality of [0.9, 0.8, 0.65, 0.5]) {
    const blob = await new Promise<Blob | null>((r) => canvas.toBlob(r, "image/jpeg", quality));
    if (blob && blob.size <= MAX_BYTES) return { mediaType: "image/jpeg", data: toBase64(await blob.arrayBuffer()) };
  }
  throw new Error("This image is too large to send.");
}
