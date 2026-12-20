/** What a hostname may look like: labels of letters, digits and dashes, at
 *  least two of them, no scheme, no port, no trailing dot. */
export const HOSTNAME = /^[a-z0-9]([a-z0-9-]*[a-z0-9])?(\.[a-z0-9]([a-z0-9-]*[a-z0-9])?)+$/;

/**
 * A hostname that answers without the user owning any DNS: sslip.io resolves
 * `<anything>.<ip-with-dashes>.sslip.io` to that address, so the generated name
 * works the moment the gateway labels land. With a server that is itself a DNS
 * name, the name hangs off it and the wildcard record is the user's to make.
 */
export function generateHost(name: string, serverHost: string, token: string): string {
  const label = `${name}-${token}`
    .toLowerCase()
    .replace(/[^a-z0-9]+/g, "-")
    .replace(/^-+|-+$/g, "");
  const ipv4 = /^\d{1,3}(\.\d{1,3}){3}$/.test(serverHost);
  const zone = ipv4 ? `${serverHost.replaceAll(".", "-")}.sslip.io` : serverHost;
  return `${label}.${zone}`.toLowerCase();
}
