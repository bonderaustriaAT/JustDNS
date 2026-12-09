// Helpers for the Conditional Forwarding pages.

import type { ForwardProtocol, ForwardRuleDraft, ForwardTarget } from "./api";

export const MAX_TARGETS = 4;

export const TUTORIAL_KEY = "justdns.cf.tutorialDone";

export function tutorialDone(): boolean {
  try {
    return localStorage.getItem(TUTORIAL_KEY) === "true";
  } catch {
    return false;
  }
}

export function markTutorialDone(): void {
  try {
    localStorage.setItem(TUTORIAL_KEY, "true");
  } catch {
    // Storage blocked: the tutorial just shows again.
  }
}

/** Whether the rule names clients in the log and overview. */
export function namesClients(rule: ForwardRuleDraft): boolean {
  return rule.kind === "network" && rule.namesInLog;
}

function ipv4(text: string): number | null {
  const parts = /^(\d{1,3})\.(\d{1,3})\.(\d{1,3})\.(\d{1,3})$/.exec(text.trim());
  if (!parts) return null;
  const octets = parts.slice(1).map(Number);
  if (octets.some((octet) => octet > 255)) return null;
  return ((octets[0] << 24) | (octets[1] << 16) | (octets[2] << 8) | octets[3]) >>> 0;
}

function isPrivateV4(ip: number): boolean {
  const a = ip >>> 24;
  const b = (ip >>> 16) & 0xff;
  return a === 10 || (a === 172 && b >= 16 && b <= 31) || (a === 192 && b === 168);
}

function coversV4(cidr: string, ip: number): boolean {
  const [base, bits] = cidr.trim().split("/");
  const start = ipv4(base ?? "");
  const prefix = Number(bits ?? "32");
  if (start === null || !Number.isInteger(prefix) || prefix < 0 || prefix > 32) return false;
  const mask = prefix === 0 ? 0 : (~0 << (32 - prefix)) >>> 0;
  return ((start & mask) >>> 0) === ((ip & mask) >>> 0);
}

/** The /24 of a domain rule's first private IPv4 target, offered as a network
 *  rule for device names; null when no target fits or a network rule already
 *  covers it. */
export function suggestedNamesNetwork(
  targets: ForwardTarget[],
  rules: Pick<ForwardRuleDraft, "kind" | "network">[],
): string | null {
  const address = targets.map((target) => target.address.trim()).find(Boolean);
  if (!address) return null;
  const host = address.split(":").length === 2 ? address.slice(0, address.indexOf(":")) : address;
  const ip = ipv4(host);
  if (ip === null || !isPrivateV4(ip)) return null;
  if (rules.some((rule) => rule.kind === "network" && coversV4(rule.network, ip))) return null;
  return `${ip >>> 24}.${(ip >>> 16) & 0xff}.${(ip >>> 8) & 0xff}.0/24`;
}

/** The network rule a domain rule brings along for device names. */
export function namesNetworkRule(domain: ForwardRuleDraft, network: string): ForwardRuleDraft {
  return {
    ...blankRule(),
    kind: "network",
    network,
    name: domain.name,
    targets: domain.targets,
    filter: domain.filter,
    namesInLog: true,
  };
}

export function blankTarget(protocol: ForwardProtocol = "plain"): ForwardTarget {
  return { protocol, address: "", serverName: "", path: "" };
}

export function blankRule(): ForwardRuleDraft {
  return {
    name: "",
    enabled: true,
    kind: "domain",
    zone: "",
    network: "",
    targets: [blankTarget()],
    devices: [],
    groups: [],
    filter: true,
    dnssec: false,
    namesInLog: true,
    note: "",
  };
}

/** Editable copy: optional target fields become empty strings. */
export function toDraft(rule: ForwardRuleDraft): ForwardRuleDraft {
  return {
    ...rule,
    targets: rule.targets.map((target) => ({
      protocol: target.protocol,
      address: target.address,
      serverName: target.serverName ?? "",
      path: target.path ?? "",
    })),
    devices: [...rule.devices],
    groups: [...rule.groups],
  };
}

/** Trimmed body for the API: unused target fields dropped. */
export function cleanRule<T extends ForwardRuleDraft>(rule: T): T {
  return {
    ...rule,
    name: rule.name.trim(),
    note: rule.note.trim(),
    zone: rule.kind === "domain" ? rule.zone.trim().toLowerCase().replace(/\.$/, "") : "",
    network: rule.kind === "network" ? rule.network.trim() : "",
    namesInLog: rule.kind === "network" ? rule.namesInLog : false,
    targets: rule.targets.map((target) => {
      const out: ForwardTarget = { protocol: target.protocol, address: target.address.trim() };
      if (target.protocol !== "plain") out.serverName = (target.serverName ?? "").trim();
      const path = (target.path ?? "").trim();
      if (target.protocol === "doh" && path) out.path = path;
      return out;
    }),
  };
}

/** Zone or network, the rule's main label. */
export function ruleScope(rule: ForwardRuleDraft): string {
  return rule.kind === "domain" ? rule.zone : rule.network;
}

/** A sensible name to test: the zone itself, or the first host of the network. */
export function exampleName(rule: ForwardRuleDraft): string {
  if (rule.kind === "domain") return rule.zone.trim();
  const [addr] = rule.network.trim().split("/");
  if (!addr) return "";
  const v4 = addr.split(".");
  if (v4.length === 4 && v4.every((part) => /^\d+$/.test(part))) {
    const last = Number(v4[3]);
    return [...v4.slice(0, 3), String(Math.min(last + 1, 254))].join(".");
  }
  if (addr.endsWith("::")) return `${addr}1`;
  return addr;
}

export function protocolLabel(protocol: ForwardProtocol): string {
  return protocol === "dot" ? "DoT" : protocol === "doh" ? "DoH" : "DNS";
}

export function sameTargets(a: ForwardTarget[], b: ForwardTarget[]): boolean {
  return JSON.stringify(cleanRule({ ...blankRule(), targets: a }).targets) ===
    JSON.stringify(cleanRule({ ...blankRule(), targets: b }).targets);
}
