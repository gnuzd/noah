/** Byte rates for the metrics screens: 1.2 MB/s, 340 KB/s, 12 B/s. */
export const rate = (bytes: number) =>
  bytes >= 1024 ** 2
    ? `${(bytes / 1024 ** 2).toFixed(1)} MB/s`
    : bytes >= 1024
      ? `${(bytes / 1024).toFixed(1)} KB/s`
      : `${Math.round(bytes)} B/s`;
