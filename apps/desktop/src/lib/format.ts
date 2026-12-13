const sizes = ["B", "KiB", "MiB", "GiB", "TiB"];

export function formatBytes(bytes: number): string {
  let index = 0;
  while (bytes >= 1024 && index < sizes.length - 1) {
    bytes /= 1024;
    index++;
  }
  return `${bytes.toFixed(index && bytes < 100 ? 1 : 0)} ${sizes[index]}`;
}
