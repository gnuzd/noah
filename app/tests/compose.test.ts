import { expect, test } from "bun:test";
import { publishedPorts, readResources, replaceImage, writeResources } from "../src/lib/compose";
import { TEMPLATES } from "../src/lib/templates";

const compose = `services:
  db:
    image: postgres:16
    deploy:
      resources:
        limits:
          cpus: "1"
          memory: 1g
  db-pool:
    image: ghcr.io/pgdogdev/pgdog:v0.1.69
    volumes:
      - ./pgdog.toml:/pgdog/pgdog.toml:ro
`;

test("reads and writes CPU, memory and disk limits without touching the rest", () => {
  expect(readResources(compose).db).toEqual({ cpus: "1", memory: "1g", disk: "" });
  expect(readResources(compose)["db-pool"]).toEqual({ cpus: "", memory: "", disk: "" });

  const next = writeResources(compose, {
    db: { cpus: "2", memory: "2g", disk: "10G" },
    "db-pool": { cpus: "0.5", memory: "512m", disk: "1G" },
  });
  expect(readResources(next)).toEqual({
    db: { cpus: "2", memory: "2g", disk: "10G" },
    "db-pool": { cpus: "0.5", memory: "512m", disk: "1G" },
  });
  expect(next).toContain("image: postgres:16");
  expect(next).toContain("./pgdog.toml:/pgdog/pgdog.toml:ro");
  expect(next).toContain("storage_opt:\n      size: 10G");
});

test("lazypock pgdog template enables pub/sub for realtime", () => {
  const files = TEMPLATES[0].files!({ httpPort: 8000, grpcPort: 7700, password: "secret" });
  expect(files["pgdog.toml"]).toContain('pooler_mode = "transaction"');
  expect(files["pgdog.toml"]).toContain("pub_sub_channel_size = 100");
});

test("reads published host ports and warns on ranges and loopback bindings", () => {
  const yaml = `services:
  app:
    image: nginx:1.27
    ports:
      - "8000:80"
      - "127.0.0.1:5432:5432"
      - "9000-9002:9000-9002"
      - "7700/udp"
  other:
    ports:
      - "8080:8080/tcp"
`;
  expect(publishedPorts(yaml)).toEqual([5432, 8000, 8080, 9000, 9001, 9002]);
});

test("replaces only the matching compose image line", () => {
  const yaml = `services:
  app:
    image: ghcr.io/acme/api:latest
  worker:
    image: "ghcr.io/acme/api:latest" # keep comment
  other:
    image: ghcr.io/acme/api:latest-extra
`;
  const next = replaceImage(yaml, "ghcr.io/acme/api:latest", "ghcr.io/acme/api:v2");
  expect(next).toContain("image: ghcr.io/acme/api:v2\n");
  expect(next).toContain('image: "ghcr.io/acme/api:v2" # keep comment');
  expect(next).toContain("image: ghcr.io/acme/api:latest-extra");
  expect(replaceImage(yaml, "ghcr.io/acme/missing:1", "ghcr.io/acme/missing:2")).toBe(yaml);
});

test("removing limits prunes the emptied mappings", () => {
  const cleared = writeResources(compose, {
    db: { cpus: "", memory: "", disk: "" },
  });
  expect(readResources(cleared).db).toEqual({ cpus: "", memory: "", disk: "" });
  expect(cleared).not.toContain("deploy:");
  expect(cleared).not.toContain("storage_opt:");
  expect(cleared).toContain("image: postgres:16");
});
