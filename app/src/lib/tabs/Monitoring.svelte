<script lang="ts">
  import AreaChart from "$lib/components/AreaChart.svelte";
  import Button from "$lib/components/ui/Button.svelte";
  import { inTauri, type ServiceSample } from "$lib/api";
  import { loadMetrics, samplesByService, type Service } from "$lib/store.svelte";
  import { CARD, CARD_HEAD, LABEL } from "$lib/ui";
  import { rate } from "$lib/utils/format";

  let { service }: { service: Service } = $props();

  const RANGES = { "15m": 900, "1h": 3_600, "24h": 86_400 } as const;
  let range = $state<keyof typeof RANGES>("1h");

  /** The browser build has no backend, so it keeps the seeded numbers. */
  const mock = $derived(!inTauri);
  const samples = $derived<ServiceSample[]>(mock ? [] : (samplesByService[service.id] ?? []));
  const times = $derived(
    samples.map((sample) =>
      new Date(sample.at * 1000).toLocaleTimeString(undefined, {
        hour: "2-digit",
        minute: "2-digit",
      }),
    ),
  );

  /** Docker reports running totals; the gap between two samples is the rate. */
  const moved = $derived.by(() => {
    const out: number[] = [];
    for (let i = 1; i < samples.length; i++) {
      const seconds = samples[i].at - samples[i - 1].at;
      if (seconds <= 0) continue;
      const delta =
        samples[i].netRx + samples[i].netTx - samples[i - 1].netRx - samples[i - 1].netTx;
      out.push(Math.max(0, delta) / seconds);
    }
    return out;
  });

  const latest = $derived(samples.at(-1));
  const cards = $derived.by(() => {
    type Card = { label: string; value: string; series: number[]; format?: (v: number) => string };
    const seeded = service.metrics;
    return [
      {
        label: "CPU",
        value: mock ? `${seeded.cpu}%` : `${Math.round(latest?.cpu ?? 0)}%`,
        series: mock ? seeded.series : samples.map((sample) => sample.cpu),
      },
      {
        label: "Memory",
        value: mock ? `${seeded.mem}%` : `${Math.round(latest?.mem ?? 0)}%`,
        series: mock ? seeded.series : samples.map((sample) => sample.mem),
      },
      {
        label: "Network",
        value: mock ? seeded.net : rate(moved.at(-1) ?? 0),
        series: mock ? seeded.series : moved,
        format: rate,
      },
    ] satisfies Card[];
  });

  $effect(() => {
    if (!inTauri) return;
    const seconds = RANGES[range];
    // Re-runs when the range or the service changes; the sampler adds a row a
    // minute, so half a minute is soon enough to catch the next one.
    void loadMetrics(service, seconds);
    const timer = setInterval(() => void loadMetrics(service, seconds), 30_000);
    return () => clearInterval(timer);
  });
</script>

<div class="flex flex-col gap-3">
  <div class="flex items-center justify-between gap-3">
    <p class="text-[12px] font-medium">CPU, memory and network · last {range}</p>
    <div class="flex items-center gap-1">
      {#each Object.keys(RANGES) as option (option)}
        <Button
          variant={range === option ? "primary" : "ghost"}
          size="sm"
          class="h-6 px-2 text-[11px]"
          onclick={() => (range = option as keyof typeof RANGES)}
        >
          {option}
        </Button>
      {/each}
    </div>
  </div>

  {#each cards as card (card.label)}
    <div class={CARD}>
      <div class={CARD_HEAD}>
        <p class={LABEL}>{card.label}</p>
        <p class="text-[16px] font-semibold tracking-tight tabular-nums">{card.value}</p>
      </div>
      <div class="px-2 pt-3 pb-1">
        <AreaChart values={card.series} labels={times} format={card.format} height={120} />
      </div>
    </div>
  {/each}

  <p class="text-[11px] text-muted">
    Summed from <span class="font-mono">docker stats</span> every 60s and kept for 24h on this
    machine. Nothing is installed on the server; history pauses while Noah is closed.
  </p>
</div>
