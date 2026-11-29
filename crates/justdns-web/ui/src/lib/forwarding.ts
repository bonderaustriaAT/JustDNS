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
