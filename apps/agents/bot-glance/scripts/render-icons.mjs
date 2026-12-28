// Renders assets/bot-glance.svg into the 512x512 application PNG and
// assets/bot-glance-tray.svg (mark only, no backdrop) into the 32x32 / 64x64 SNI ARGB32 bitmaps.
import { execFileSync } from 'node:child_process';
import { readFileSync, writeFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { inflateSync } from 'node:zlib';

const ROOT = join(dirname(fileURLToPath(import.meta.url)), '..');
const SVG_PATH = join(ROOT, 'assets', 'bot-glance.svg');
const TRAY_SVG_PATH = join(ROOT, 'assets', 'bot-glance-tray.svg');
const PNG_512_PATH = join(ROOT, 'assets', 'bot-glance.png');
const PNG_SIG = Buffer.from([137, 80, 78, 71, 13, 10, 26, 10]);

function rsvgPng(size, svgPath = SVG_PATH) {
  return execFileSync('rsvg-convert', ['-w', String(size), '-h', String(size), svgPath]);
}

function paeth(a, b, c) {
  const p = a + b - c;
  const pa = Math.abs(p - a);
  const pb = Math.abs(p - b);
  const pc = Math.abs(p - c);
  if (pa <= pb && pa <= pc) return a;
  if (pb <= pc) return b;
  return c;
}

function decodeRgbaPng(buffer) {
  if (buffer.length < 8 || !buffer.subarray(0, 8).equals(PNG_SIG)) {
    throw new Error('Invalid PNG signature');
  }
  let offset = 8;
  let width = 0;
  let height = 0;
  const idatChunks = [];

  while (offset < buffer.length) {
    const length = buffer.readUInt32BE(offset);
    const type = buffer.toString('ascii', offset + 4, offset + 8);
    const dataStart = offset + 8;
    const dataEnd = dataStart + length;
    const data = buffer.subarray(dataStart, dataEnd);
    offset = dataEnd + 4; // skip CRC

    if (type === 'IHDR') {
      width = data.readUInt32BE(0);
      height = data.readUInt32BE(4);
      const bitDepth = data[8];
      const colorType = data[9];
      const compression = data[10];
      const filter = data[11];
      const interlace = data[12];
      if (bitDepth !== 8 || colorType !== 6 || compression !== 0 || filter !== 0 || interlace !== 0) {
        throw new Error(
          `Unsupported PNG format: bitDepth=${bitDepth}, colorType=${colorType}, interlace=${interlace}`,
        );
      }
    } else if (type === 'IDAT') {
      idatChunks.push(data);
    } else if (type === 'IEND') {
      break;
    }
  }

  if (width === 0 || height === 0) {
    throw new Error('Missing PNG IHDR dimensions');
  }

  const inflated = inflateSync(Buffer.concat(idatChunks));
  const bpp = 4;
  const stride = width * bpp;
  const expectedLength = height * (stride + 1);
  if (inflated.length !== expectedLength) {
    throw new Error(`Unexpected PNG scanline buffer size: ${inflated.length} != ${expectedLength}`);
  }

  const rgba = Buffer.alloc(width * height * bpp);
  for (let y = 0; y < height; y++) {
    const rowStart = y * (stride + 1);
    const filterType = inflated[rowStart];
    const src = inflated.subarray(rowStart + 1, rowStart + 1 + stride);
    const dstOffset = y * stride;
    const prevOffset = (y - 1) * stride;

    for (let i = 0; i < stride; i++) {
      const x = src[i];
      const a = i >= bpp ? rgba[dstOffset + i - bpp] : 0;
      const b = y > 0 ? rgba[prevOffset + i] : 0;
      const c = y > 0 && i >= bpp ? rgba[prevOffset + i - bpp] : 0;

      let value;
      switch (filterType) {
        case 0:
          value = x;
          break;
        case 1:
          value = (x + a) & 0xff;
          break;
        case 2:
          value = (x + b) & 0xff;
          break;
        case 3:
          value = (x + ((a + b) >> 1)) & 0xff;
          break;
        case 4:
          value = (x + paeth(a, b, c)) & 0xff;
          break;
        default:
          throw new Error(`Unsupported PNG filter type: ${filterType}`);
      }
      rgba[dstOffset + i] = value;
    }
  }

  return { width, height, rgba };
}

function rgbaToSniArgb(rgba, size) {
  const expectedBytes = size * size * 4;
  if (rgba.length !== expectedBytes) {
    throw new Error(`RGBA buffer size mismatch: ${rgba.length} != ${expectedBytes}`);
  }
  const argb = Buffer.alloc(expectedBytes);
  for (let i = 0; i < expectedBytes; i += 4) {
    argb[i] = rgba[i + 3];
    argb[i + 1] = rgba[i];
    argb[i + 2] = rgba[i + 1];
    argb[i + 3] = rgba[i + 2];
  }
  if (argb[0] !== 0) {
    throw new Error(`Expected transparent top-left pixel at ${size}x${size}, got alpha=${argb[0]}`);
  }
  const centerIdx = ((size >> 1) * size + (size >> 1)) * 4;
  if (argb[centerIdx] !== 255) {
    throw new Error(`Expected opaque center pixel at ${size}x${size}, got alpha=${argb[centerIdx]}`);
  }
  return argb;
}

// Verify SVGs exist before rendering.
readFileSync(SVG_PATH, 'utf8');
readFileSync(TRAY_SVG_PATH, 'utf8');

const png512 = rsvgPng(512);
writeFileSync(PNG_512_PATH, png512);
console.log(`wrote ${PNG_512_PATH} (${png512.length} bytes)`);

for (const size of [32, 64]) {
  const png = rsvgPng(size, TRAY_SVG_PATH);
  const decoded = decodeRgbaPng(png);
  if (decoded.width !== size || decoded.height !== size) {
    throw new Error(`Rendered size mismatch: expected ${size}x${size}, got ${decoded.width}x${decoded.height}`);
  }
  const argb = rgbaToSniArgb(decoded.rgba, size);
  const outPath = join(ROOT, 'assets', `tray-${size}.argb`);
  writeFileSync(outPath, argb);
  console.log(`wrote ${outPath} (${argb.length} bytes)`);
}
