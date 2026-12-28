// Synthetic ground truth. Render four bars without fonts or external assets.
import { crc32, deflateSync } from 'node:zlib';

function word(n) {
  const bytes = Buffer.alloc(4);
  bytes.writeUInt32BE(n);
  return bytes;
}

function chunk(tag, data) {
  const body = Buffer.concat([Buffer.from(tag), data]);
  return Buffer.concat([word(data.length), body, word(crc32(body))]);
}

const width = 480,
  height = 320,
  base = 300,
  spacing = width / 4;
function bounds(values, index) {
  const center = spacing * (index + 0.5);
  return {
    left: center - 37,
    right: center + 38,
    top: base - values[index] * 3,
    bottom: base,
  };
}

export function overlap(values, index, box) {
  const rect = bounds(values, index);
  const area = r => (r.right - r.left) * (r.bottom - r.top);
  const predicted = {
    left: box.left * width,
    right: box.right * width,
    top: box.top * height,
    bottom: box.bottom * height,
  };
  const intersection =
    Math.max(
      0,
      Math.min(rect.right, predicted.right) -
        Math.max(rect.left, predicted.left)
    ) *
    Math.max(
      0,
      Math.min(rect.bottom, predicted.bottom) -
        Math.max(rect.top, predicted.top)
    );
  return intersection / (area(rect) + area(predicted) - intersection);
}

export function chart(values, highlight = -1) {
  const stride = 1 + 3 * width;
  const bars = values.map((_, index) => bounds(values, index));
  const pixels = Buffer.alloc(height * stride, 255);
  for (let y = 0; y < height; y++) {
    pixels[y * stride] = 0;
    for (let x = 0; x < width; x++) {
      const bar = Math.floor(x / spacing);
      const rect = bars[bar];
      if (y >= base && y < base + 3)
        pixels.writeUIntBE(0x202020, y * stride + 1 + 3 * x, 3);
      if (x >= rect.left && x < rect.right && y < rect.bottom && y >= rect.top)
        pixels.writeUIntBE(
          bar === highlight ? 0xdf2222 : 0x146ac0,
          y * stride + 1 + 3 * x,
          3
        );
    }
  }
  return Buffer.concat([
    Buffer.from('89504e470d0a1a0a', 'hex'),
    chunk(
      'IHDR',
      Buffer.concat([word(width), word(height), Buffer.from([8, 2, 0, 0, 0])])
    ),
    chunk('IDAT', deflateSync(pixels)),
    chunk('IEND', Buffer.alloc(0)),
  ]);
}
