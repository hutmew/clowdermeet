/** The height of the strip below the picture, which the server cuts off later. */
export const stripHeight = 16;

/**
 * Writes the position in the audio files that the picture belongs to into the strip, so that the server
 * can read from any picture when it was made: 32 bits of milliseconds and 8 bits to check them, the
 * highest first, as black and white fields. The other end is crates/recorder/src/video/strip.rs.
 */
export function drawStrip(draw: CanvasRenderingContext2D, ms: number) {
  const { width, height } = draw.canvas;
  const time = Math.round(ms);
  const bytes = [24, 16, 8, 0].map((shift) => (time >>> shift) & 0xff);
  const check = bytes.reduce((sum, byte) => (sum * 31 + byte) & 0xff, 0x5a);
  [...bytes, check].forEach((byte, n) => {
    for (let bit = 0; bit < 8; bit++) {
      draw.fillStyle = byte & (0x80 >> bit) ? "#e0e0e0" : "#202020";
      draw.fillRect(((n * 8 + bit) * width) / 40, 0, width / 40, height);
    }
  });
}
