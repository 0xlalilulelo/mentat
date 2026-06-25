// Hand-rolled deterministic graph SVG — no physics, no charting lib (PRD §8
// durability). Two layouts share one renderer:
//   • "dag"     — layered topological columns for the module prereq graph (§6.2),
//                 x = backend-computed `layer`, y = order within the column.
//   • "network" — a stable ring for the note link network (§6.4), angle by node
//                 index. Clicking a node calls `onSelect`.
import { useMemo } from "react";
import type { Graph, GraphNode } from "../api/types";
import { Empty } from "./ui";

interface GraphViewProps {
  graph: Graph;
  layout: "dag" | "network";
  selectedId?: number | null;
  onSelect?: (id: number) => void;
  height?: number;
}

// Module status / note type → colour, reusing the app palette.
function nodeColor(status: string): string {
  switch (status) {
    case "active":
      return "var(--good)";
    case "done":
    case "permanent":
      return "var(--accent)";
    case "consolidating":
    case "literature":
      return "var(--warn)";
    case "moc":
      return "var(--accent-2)";
    default:
      return "var(--text-faint)";
  }
}

function clip(label: string, max: number): string {
  return label.length <= max ? label : `${label.slice(0, max - 1)}…`;
}

export function GraphView({
  graph,
  layout,
  selectedId,
  onSelect,
  height = 460,
}: GraphViewProps) {
  const placed = useMemo(
    () => (layout === "dag" ? layoutDag(graph) : layoutNetwork(graph)),
    [graph, layout],
  );

  if (graph.nodes.length === 0) return <Empty>No nodes to graph yet.</Empty>;

  const { positions, width, height: h } = placed;
  const pos = (id: number) => positions.get(id);
  const neighbours = new Set<number>();
  if (selectedId != null) {
    for (const e of graph.edges) {
      if (e.from === selectedId) neighbours.add(e.to);
      if (e.to === selectedId) neighbours.add(e.from);
    }
  }

  return (
    <div className="graph-scroll">
      <svg
        viewBox={`0 0 ${width} ${h}`}
        width={layout === "dag" ? width : "100%"}
        height={height}
        role="img"
        preserveAspectRatio="xMidYMid meet"
      >
        {/* Edges */}
        {graph.edges.map((e, i) => {
          const a = pos(e.from);
          const b = pos(e.to);
          if (!a || !b) return null;
          const active =
            selectedId != null && (e.from === selectedId || e.to === selectedId);
          const stroke = active ? "var(--accent)" : "var(--line-2)";
          if (layout === "dag") {
            const x1 = a.x + NODE_W;
            const y1 = a.y + NODE_H / 2;
            const x2 = b.x;
            const y2 = b.y + NODE_H / 2;
            const mx = (x1 + x2) / 2;
            return (
              <path
                key={i}
                d={`M${x1},${y1} C${mx},${y1} ${mx},${y2} ${x2},${y2}`}
                fill="none"
                stroke={stroke}
                strokeWidth={active ? 1.8 : 1}
                opacity={0.8}
              />
            );
          }
          return (
            <line
              key={i}
              x1={a.x}
              y1={a.y}
              x2={b.x}
              y2={b.y}
              stroke={stroke}
              strokeWidth={active ? 1.8 : 1}
              opacity={selectedId != null && !active ? 0.25 : 0.6}
            />
          );
        })}

        {/* Nodes */}
        {graph.nodes.map((n) => {
          const p = pos(n.id);
          if (!p) return null;
          const color = nodeColor(n.status);
          const isSel = n.id === selectedId;
          const dim = selectedId != null && !isSel && !neighbours.has(n.id);
          if (layout === "dag") {
            return (
              <g
                key={n.id}
                transform={`translate(${p.x},${p.y})`}
                className="graph-node"
                onClick={() => onSelect?.(n.id)}
                opacity={dim ? 0.4 : 1}
              >
                <rect
                  width={NODE_W}
                  height={NODE_H}
                  rx={7}
                  fill="var(--bg-2)"
                  stroke={isSel ? "var(--accent)" : color}
                  strokeWidth={isSel ? 2 : 1.2}
                />
                <circle cx={12} cy={NODE_H / 2} r={4} fill={color} />
                <text x={24} y={NODE_H / 2 + 4} fontSize={12} fill="var(--text)">
                  {clip(n.label, 20)}
                </text>
              </g>
            );
          }
          return (
            <g
              key={n.id}
              className="graph-node"
              onClick={() => onSelect?.(n.id)}
              opacity={dim ? 0.35 : 1}
            >
              <circle
                cx={p.x}
                cy={p.y}
                r={isSel ? 8 : 5.5}
                fill={color}
                stroke={isSel ? "var(--accent)" : "transparent"}
                strokeWidth={2}
              />
              <text
                x={p.x + (p.x > width / 2 ? -9 : 9)}
                y={p.y + 4}
                fontSize={11}
                textAnchor={p.x > width / 2 ? "end" : "start"}
                fill={isSel ? "var(--text)" : "var(--text-dim)"}
              >
                {clip(n.label, 22)}
              </text>
            </g>
          );
        })}
      </svg>
    </div>
  );
}

const NODE_W = 168;
const NODE_H = 34;

interface Placed {
  positions: Map<number, { x: number; y: number }>;
  width: number;
  height: number;
}

// Layered columns: x by topological layer, y stacked within the layer.
function layoutDag(graph: Graph): Placed {
  const PAD = 20;
  const COL = NODE_W + 80;
  const ROW = NODE_H + 16;
  const byLayer = new Map<number, GraphNode[]>();
  for (const n of graph.nodes) {
    const arr = byLayer.get(n.layer) ?? [];
    arr.push(n);
    byLayer.set(n.layer, arr);
  }
  const positions = new Map<number, { x: number; y: number }>();
  let maxRows = 0;
  let maxLayer = 0;
  for (const [layer, nodes] of byLayer) {
    maxLayer = Math.max(maxLayer, layer);
    maxRows = Math.max(maxRows, nodes.length);
    nodes.forEach((n, i) => {
      positions.set(n.id, { x: PAD + layer * COL, y: PAD + i * ROW });
    });
  }
  return {
    positions,
    width: PAD * 2 + (maxLayer + 1) * COL - 80,
    height: PAD * 2 + Math.max(maxRows, 1) * ROW,
  };
}

// Stable ring: angle by node index (deterministic, no physics).
function layoutNetwork(graph: Graph): Placed {
  const n = graph.nodes.length;
  const r = Math.min(300, 70 + n * 16);
  const size = (r + 90) * 2;
  const cx = size / 2;
  const cy = size / 2;
  const positions = new Map<number, { x: number; y: number }>();
  graph.nodes.forEach((node, i) => {
    if (n === 1) {
      positions.set(node.id, { x: cx, y: cy });
      return;
    }
    const a = -Math.PI / 2 + (i / n) * Math.PI * 2;
    positions.set(node.id, { x: cx + r * Math.cos(a), y: cy + r * Math.sin(a) });
  });
  return { positions, width: size, height: size };
}
