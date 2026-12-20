<script lang="ts">
  import { untrack } from "svelte";
  import { Chart, registerables, type TooltipItem } from "chart.js";

  // chart.js/auto would pull every controller; the app draws lines only.
  Chart.register(...registerables);

  type Props = {
    values: number[];
    /** Tick and tooltip text. Defaults to a rounded percentage. */
    format?: (value: number) => string;
    /** Y ceiling; leave out to fit the data. */
    max?: number;
    /** Clock times under the line. Without them the x axis stays hidden. */
    labels?: string[];
    /** Pixel height of the plot. */
    height?: number;
    /** A card sparkline: the number carries the value, so axes stay off. */
    spark?: boolean;
    /** Over budget, the line goes red like the gauge it replaced. */
    tone?: "primary" | "error";
  };

  let {
    values,
    format = (value: number) => `${Math.round(value)}%`,
    max,
    labels,
    height = 72,
    spark = false,
    tone = "primary",
  }: Props = $props();

  // Chart.js wants literal colours; these are the values app.css defines.
  // shortcut: read once, so a live OS theme flip repaints on the next mount.
  const shades = () =>
    window.matchMedia("(prefers-color-scheme: dark)").matches
      ? {
          line: "#c8f26d",
          error: "#ff6170",
          grid: "rgba(236,238,241,0.10)",
          tick: "rgba(236,238,241,0.58)",
          panel: "#22242a",
          text: "#eceef1",
        }
      : {
          line: "#4a840a",
          error: "#d43a4a",
          grid: "rgba(22,23,26,0.08)",
          tick: "rgba(22,23,26,0.56)",
          panel: "#ffffff",
          text: "#16171a",
        };

  /** Chart.js needs a label per point; without clock times the index will do. */
  const axisLabels = (times: string[] | undefined, count: number) =>
    times?.length ? times : Array.from({ length: count }, (_, i) => String(i));

  let canvas: HTMLCanvasElement;
  let chart = $state.raw<Chart>();

  $effect(() => {
    const colors = shades();
    const line = tone === "error" ? colors.error : colors.line;
    // Read untracked: new points arrive every poll and must not rebuild the chart.
    const shown = untrack(() => labels !== undefined);
    const start = untrack(() => [...values]);

    chart = new Chart(canvas, {
      type: "line",
      data: {
        labels: axisLabels(untrack(() => labels), start.length),
        datasets: [
          {
            data: start,
            borderColor: line,
            backgroundColor: `${line}22`,
            borderWidth: 1.5,
            fill: true,
            tension: 0.3,
            spanGaps: true,
            pointRadius: 0,
            pointHoverRadius: 3,
            pointHitRadius: 8,
          },
        ],
      },
      options: {
        responsive: true,
        maintainAspectRatio: false,
        animation: false,
        interaction: { mode: "index", intersect: false },
        plugins: {
          legend: { display: false },
          tooltip: {
            backgroundColor: colors.panel,
            borderColor: colors.grid,
            borderWidth: 1,
            titleColor: colors.tick,
            bodyColor: colors.text,
            displayColors: false,
            padding: 8,
            cornerRadius: 6,
            callbacks: { label: (item: TooltipItem<"line">) => format(item.parsed.y ?? 0) },
          },
        },
        scales: {
          x: {
            display: shown && !spark,
            grid: { display: false },
            border: { display: false },
            ticks: {
              color: colors.tick,
              font: { size: 10 },
              maxRotation: 0,
              autoSkip: true,
              maxTicksLimit: 4,
              // Props are read here, not in the effect, so new labels do not
              // rebuild the chart.
              callback: (_value, index) => labels?.[index] ?? "",
            },
          },
          y: {
            display: !spark,
            min: 0,
            max,
            grid: { display: !spark, color: colors.grid, drawTicks: false },
            border: { display: false },
            ticks: {
              color: colors.tick,
              font: { size: 10 },
              maxTicksLimit: 3,
              callback: (value) => format(Number(value)),
            },
          },
        },
      },
    });

    return () => chart?.destroy();
  });

  $effect(() => {
    if (!chart) return;
    const next = [...values];
    chart.data.labels = axisLabels(labels, next.length);
    chart.data.datasets[0].data = next;
    chart.update("none");
  });
</script>

<div style="height: {height}px">
  <canvas bind:this={canvas}></canvas>
</div>
