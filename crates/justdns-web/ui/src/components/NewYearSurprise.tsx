// SPDX-FileCopyrightText: 2026 JustDNS contributors
// SPDX-License-Identifier: AGPL-3.0-or-later

import { useCallback, useEffect, useRef, useState } from "react";

import { useI18n } from "../lib/i18n";
import styles from "./NewYearSurprise.module.css";

const SEEN_KEY = "justdns.newYear2027Seen";
const START = Date.UTC(2027, 0, 1, 0, 1);
const END = Date.UTC(2027, 0, 11, 0, 0);

function inWindow(): boolean {
  const now = Date.now();
  return now >= START && now < END;
}

function alreadySeen(): boolean {
  try {
    return localStorage.getItem(SEEN_KEY) === "1";
  } catch {
    return true;
  }
}

function markSeen() {
  try {
    localStorage.setItem(SEEN_KEY, "1");
  } catch {
    /* Speicher voll oder gesperrt */
  }
}

// Farb-Paletten
const COLORS: Record<string, string[]> = {
  gold: ["#ffd700", "#ffec80", "#ffc800", "#fff4cc", "#e6a800"],
  red: ["#ff3333", "#ff6666", "#ff1a1a", "#ff9999", "#cc0000"],
  blue: ["#3399ff", "#66b3ff", "#1a8cff", "#99ccff", "#0066cc"],
  green: ["#33ff66", "#66ff99", "#1aff4d", "#99ffb3", "#00cc33"],
  purple: ["#cc33ff", "#dd66ff", "#bb00ff", "#ee99ff", "#9900cc"],
  white: ["#ffffff", "#f0f0ff", "#e8e8ff", "#d0d0ff", "#c8c8ff"],
  silver: ["#c0c0c0", "#d8d8d8", "#e0e0e0", "#a8a8a8", "#f0f0f0"],
  orange: ["#ff8800", "#ffaa33", "#ff6600", "#ffcc66", "#cc5500"],
  pink: ["#ff66aa", "#ff99cc", "#ff3388", "#ffbbdd", "#cc0055"],
};
function pick<T>(arr: T[]): T {
  return arr[Math.floor(Math.random() * arr.length)];
}
function rand(a: number, b: number) {
  return Math.random() * (b - a) + a;
}
function hexToRgb(hex: string): [number, number, number] {
  return [
    parseInt(hex.slice(1, 3), 16),
    parseInt(hex.slice(3, 5), 16),
    parseInt(hex.slice(5, 7), 16),
  ];
}

interface Particle {
  x: number;
  y: number;
  vx: number;
  vy: number;
  rgb: [number, number, number];
  life: number;
  maxLife: number;
  size: number;
  type: string;
  trail: { x: number; y: number; l: number }[];
  twinkle: number;
}

function makeParticle(
  x: number, y: number, vx: number, vy: number,
  col: string, life: number, size: number, type: string,
): Particle {
  return {
    x, y, vx, vy,
    rgb: hexToRgb(col),
    life, maxLife: life, size,
    type, trail: [], twinkle: Math.random() * Math.PI * 2,
  };
}

interface Flash { x: number; y: number; life: number }

type ScheduleEntry =
  | { t: number; x: number; y: number; type: string; pal: string; fn?: undefined }
  | { t: number; fn: "waterfall"; y: number; x?: undefined; type?: undefined; pal?: undefined }
  | { t: number; fn: "fountain"; x: number; y?: undefined; type?: undefined; pal?: undefined };

const SCHEDULE: ScheduleEntry[] = [
  { t: 30, x: 0.5, y: 0.35, type: "chrysanthemum", pal: "gold" },
  { t: 80, x: 0.3, y: 0.3, type: "big", pal: "red" },
  { t: 110, x: 0.7, y: 0.28, type: "big", pal: "blue" },
  { t: 160, x: 0.4, y: 0.32, type: "willow", pal: "gold" },
  { t: 200, x: 0.6, y: 0.25, type: "ring", pal: "purple" },
  { t: 230, x: 0.25, y: 0.35, type: "chrysanthemum", pal: "green" },
  { t: 260, x: 0.75, y: 0.3, type: "palm", pal: "orange" },
  { t: 300, fn: "waterfall", y: 0.2 },
  { t: 340, x: 0.5, y: 0.28, type: "big", pal: "pink" },
  { t: 370, x: 0.35, y: 0.32, type: "willow", pal: "silver" },
  { t: 400, x: 0.65, y: 0.3, type: "ring", pal: "gold" },
  { t: 430, fn: "fountain", x: 0.2 },
  { t: 430, fn: "fountain", x: 0.5 },
  { t: 430, fn: "fountain", x: 0.8 },
  { t: 470, fn: "fountain", x: 0.3 },
  { t: 470, fn: "fountain", x: 0.7 },
  { t: 500, x: 0.3, y: 0.25, type: "big", pal: "red" },
  { t: 500, x: 0.5, y: 0.2, type: "big", pal: "gold" },
  { t: 500, x: 0.7, y: 0.25, type: "big", pal: "blue" },
  { t: 530, x: 0.2, y: 0.3, type: "chrysanthemum", pal: "purple" },
  { t: 530, x: 0.8, y: 0.3, type: "chrysanthemum", pal: "green" },
  { t: 560, x: 0.4, y: 0.22, type: "willow", pal: "gold" },
  { t: 560, x: 0.6, y: 0.22, type: "willow", pal: "gold" },
  { t: 590, x: 0.5, y: 0.18, type: "big", pal: "white" },
  { t: 620, x: 0.3, y: 0.25, type: "big", pal: "gold" },
  { t: 620, x: 0.5, y: 0.2, type: "big", pal: "gold" },
  { t: 620, x: 0.7, y: 0.25, type: "big", pal: "gold" },
];

export function NewYearSurprise() {
  const { t } = useI18n();
  const [visible, setVisible] = useState(() => inWindow() && !alreadySeen());
  const canvasRef = useRef<HTMLCanvasElement>(null);
  const rafRef = useRef(0);
  const [textVisible, setTextVisible] = useState(false);
  const [btnVisible, setBtnVisible] = useState(false);

  const close = useCallback(() => {
    markSeen();
    cancelAnimationFrame(rafRef.current);
    setVisible(false);
  }, []);

  useEffect(() => {
    if (!visible) return;
    document.body.style.overflow = "hidden";

    const reduced =
      document.documentElement.hasAttribute("data-reduce-motion") ||
      matchMedia("(prefers-reduced-motion: reduce)").matches;

    const canvas = canvasRef.current;
    if (!canvas) return;
    const ctx = canvas.getContext("2d")!;

    let W = window.innerWidth;
    let H = window.innerHeight;
    const dpr = Math.min(devicePixelRatio || 1, 2);

    function resize() {
      W = window.innerWidth;
      H = window.innerHeight;
      canvas!.width = W * dpr;
      canvas!.height = H * dpr;
      canvas!.style.width = W + "px";
      canvas!.style.height = H + "px";
      ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
      initStars();
    }

    // Sterne
    let stars: { x: number; y: number; r: number; phase: number; speed: number }[] = [];
    function initStars() {
      stars = [];
      for (let i = 0; i < 200; i++) {
        stars.push({
          x: Math.random() * W,
          y: Math.random() * H * 0.7,
          r: Math.random() * 1.5 + 0.3,
          phase: Math.random() * Math.PI * 2,
          speed: Math.random() * 2 + 1,
        });
      }
    }

    function drawSky(t: number) {
      const g = ctx.createLinearGradient(0, 0, 0, H);
      g.addColorStop(0, "#020118");
      g.addColorStop(0.5, "#06061a");
      g.addColorStop(1, "#0a0a2e");
      ctx.fillStyle = g;
      ctx.fillRect(0, 0, W, H);
      for (const s of stars) {
        const a = 0.3 + 0.7 * ((Math.sin(t * 0.001 * s.speed + s.phase) + 1) / 2);
        ctx.beginPath();
        ctx.arc(s.x, s.y, s.r, 0, Math.PI * 2);
        ctx.fillStyle = `rgba(255,255,240,${a})`;
        ctx.fill();
      }
    }

    const particles: Particle[] = [];
    const flashes: Flash[] = [];

    function flash(x: number, y: number) {
      flashes.push({ x, y, life: 15 });
    }

    function drawFlashes() {
      for (let i = flashes.length - 1; i >= 0; i--) {
        const f = flashes[i];
        const a = (f.life / 15) * 0.15;
        const r = 200 + 100 * (1 - f.life / 15);
        const g = ctx.createRadialGradient(f.x, f.y, 0, f.x, f.y, r);
        g.addColorStop(0, `rgba(255,255,200,${a})`);
        g.addColorStop(1, "rgba(255,255,200,0)");
        ctx.fillStyle = g;
        ctx.fillRect(f.x - r, f.y - r, r * 2, r * 2);
        f.life--;
        if (f.life <= 0) flashes.splice(i, 1);
      }
    }

    function explode(x: number, y: number, type: string, palette: string) {
      const cols = COLORS[palette] || COLORS.gold;
      const n =
        type === "big" ? 140 : type === "ring" ? 80 :
        type === "willow" ? 100 : type === "chrysanthemum" ? 120 :
        type === "palm" ? 90 : 70;
      const speed =
        type === "big" ? 6 : type === "willow" ? 4 : type === "palm" ? 5.5 : 4.5;
      const life = type === "willow" ? 130 : type === "chrysanthemum" ? 110 : 90;
      for (let i = 0; i < n; i++) {
        const a = (Math.PI * 2 * i) / n + rand(-0.1, 0.1);
        let s = rand(speed * 0.4, speed);
        if (type === "ring") s = rand(speed * 0.85, speed * 1.1);
        if (type === "palm") {
          s = rand(speed * 0.3, speed);
          if (i < n * 0.3) s *= 0.4;
        }
        const ptype =
          type === "willow" ? "willow" : type === "chrysanthemum" ? "sparkle" : "normal";
        particles.push(
          makeParticle(x, y, Math.cos(a) * s, Math.sin(a) * s - 1, pick(cols), rand(life * 0.7, life), rand(1.5, 3), ptype),
        );
      }
      flash(x, y);
    }

    function waterfall(y: number) {
      for (let x = 50; x < W - 50; x += 8) {
        particles.push(
          makeParticle(x + rand(-4, 4), y + rand(-10, 10), rand(-0.5, 0.5), rand(0.5, 2), pick(COLORS.gold), rand(80, 130), rand(1, 2.5), "waterfall"),
        );
      }
      flash(W / 2, y);
    }

    function fountain(x: number) {
      const cols = COLORS[pick(["gold", "silver", "white"])];
      for (let i = 0; i < 40; i++) {
        particles.push(
          makeParticle(x, H, rand(-1.5, 1.5), rand(-8, -4), pick(cols), rand(50, 80), rand(1, 2), "sparkle"),
        );
      }
    }

    function updateParticle(p: Particle) {
      p.trail.push({ x: p.x, y: p.y, l: p.life / p.maxLife });
      if (p.trail.length > 12) p.trail.shift();
      p.x += p.vx;
      p.y += p.vy;
      p.vy += 0.12;
      p.vx *= 0.995;
      if (p.type === "sparkle") { p.vx *= 0.98; p.vy += 0.02; }
      if (p.type === "willow") { p.vy += 0.06; p.vx *= 0.992; }
      if (p.type === "waterfall") { p.vy += 0.15; p.vx *= 0.99; }
      p.life -= 1;
      p.twinkle += 0.15;
    }

    function drawParticle(p: Particle) {
      const a = Math.max(0, p.life / p.maxLife);
      if (a <= 0) return;
      const [r, g, b] = p.rgb;
      for (let i = 0; i < p.trail.length; i++) {
        const tr = p.trail[i];
        const ta = tr.l * a * 0.25 * (i / p.trail.length);
        ctx.beginPath();
        ctx.arc(tr.x, tr.y, p.size * 0.6 * (i / p.trail.length), 0, Math.PI * 2);
        ctx.fillStyle = `rgba(${r},${g},${b},${ta})`;
        ctx.fill();
      }
      let sa = a;
      if (p.type === "sparkle") sa *= 0.5 + 0.5 * Math.abs(Math.sin(p.twinkle));
      ctx.beginPath();
      ctx.arc(p.x, p.y, p.size * sa, 0, Math.PI * 2);
      ctx.fillStyle = `rgba(${r},${g},${b},${sa})`;
      ctx.fill();
      if (sa > 0.6) {
        ctx.beginPath();
        ctx.arc(p.x, p.y, p.size * sa * 2, 0, Math.PI * 2);
        ctx.fillStyle = `rgba(${r},${g},${b},${(sa - 0.6) * 0.3})`;
        ctx.fill();
      }
    }

    resize();
    window.addEventListener("resize", resize);

    if (reduced) {
      drawSky(0);
      ctx.globalAlpha = 0.6;
      for (let i = 0; i < 60; i++) {
        const a = (Math.PI * 2 * i) / 60;
        const s = rand(40, 120);
        const c = hexToRgb(pick(COLORS.gold));
        ctx.beginPath();
        ctx.arc(W / 2 + Math.cos(a) * s, H * 0.3 + Math.sin(a) * s, rand(2, 4), 0, Math.PI * 2);
        ctx.fillStyle = `rgba(${c[0]},${c[1]},${c[2]},0.8)`;
        ctx.fill();
      }
      for (let i = 0; i < 40; i++) {
        const a = (Math.PI * 2 * i) / 40;
        const s = rand(30, 90);
        const c = hexToRgb(pick(COLORS.red));
        ctx.beginPath();
        ctx.arc(W * 0.3 + Math.cos(a) * s, H * 0.35 + Math.sin(a) * s, rand(2, 3), 0, Math.PI * 2);
        ctx.fillStyle = `rgba(${c[0]},${c[1]},${c[2]},0.8)`;
        ctx.fill();
      }
      for (let i = 0; i < 40; i++) {
        const a = (Math.PI * 2 * i) / 40;
        const s = rand(30, 90);
        const c = hexToRgb(pick(COLORS.blue));
        ctx.beginPath();
        ctx.arc(W * 0.7 + Math.cos(a) * s, H * 0.35 + Math.sin(a) * s, rand(2, 3), 0, Math.PI * 2);
        ctx.fillStyle = `rgba(${c[0]},${c[1]},${c[2]},0.8)`;
        ctx.fill();
      }
      ctx.globalAlpha = 1;
      setTextVisible(true);
      setBtnVisible(true);
      return () => { window.removeEventListener("resize", resize); document.body.style.overflow = ""; };
    }

    let frame = 0;
    let fadeAlpha = 1;
    setTextVisible(false);
    setBtnVisible(false);
    setTimeout(() => setTextVisible(true), 800);
    setTimeout(() => setBtnVisible(true), 2000);

    function loop() {
      ctx.globalAlpha = 1;
      ctx.clearRect(0, 0, W, H);
      drawSky(frame * 16);

      for (const s of SCHEDULE) {
        if (frame === s.t) {
          if (s.fn === "waterfall") waterfall(s.y! * H);
          else if (s.fn === "fountain") fountain(s.x! * W);
          else explode(s.x! * W, s.y! * H, s.type!, s.pal!);
        }
      }

      if (frame > 460 && frame % 3 === 0) {
        fountain(rand(0.1, 0.9) * W);
      }

      drawFlashes();

      for (let i = particles.length - 1; i >= 0; i--) {
        updateParticle(particles[i]);
        drawParticle(particles[i]);
        if (particles[i].life <= 0) particles.splice(i, 1);
      }

      if (frame > 700) {
        fadeAlpha = Math.max(0, fadeAlpha - 0.008);
        ctx.globalAlpha = fadeAlpha;
        if (fadeAlpha <= 0) {
          markSeen();
          setVisible(false);
          return;
        }
      }

      frame++;
      if (particles.length > 3000) particles.splice(0, particles.length - 3000);
      rafRef.current = requestAnimationFrame(loop);
    }

    rafRef.current = requestAnimationFrame(loop);

    return () => {
      cancelAnimationFrame(rafRef.current);
      window.removeEventListener("resize", resize);
      document.body.style.overflow = "";
    };
  }, [visible]);

  useEffect(() => {
    if (!visible) return;
    function onKey(e: KeyboardEvent) {
      if (e.key === "Escape") close();
    }
    document.addEventListener("keydown", onKey);
    return () => document.removeEventListener("keydown", onKey);
  }, [visible, close]);

  if (!visible) return null;

  return (
    <div className={styles.overlay}>
      <canvas ref={canvasRef} className={styles.canvas} />
      <div className={`${styles.text} ${textVisible ? styles.textVisible : ""}`}>
        <h1 className={styles.heading}>
          {t("newyear.heading").split("\n").map((line, i) => (
            <span key={i}>{i > 0 && <br />}{line}</span>
          ))}
        </h1>
        <p className={styles.sub}>{t("newyear.sub")}</p>
      </div>
      <button
        type="button"
        className={styles.close}
        aria-label={t("nav.close")}
        onClick={close}
      >
        &times;
      </button>
      <button
        type="button"
        className={`${styles.btnClose} ${btnVisible ? styles.btnCloseVisible : ""}`}
        onClick={close}
      >
        {t("nav.close")}
      </button>
    </div>
  );
}
