// 减少动效（prefers-reduced-motion）单测：相机/布局/云噪声四件事一起关，
// 并锁住引擎接线（不是各写一份分支）。
import { readFileSync } from "node:fs";
import { resolve } from "node:path";
import { afterEach, describe, expect, it, vi } from "vitest";
import { motionPolicy, prefersReducedMotion } from "./graph-canvas-helpers";

describe("prefers-reduced-motion（ACC-O-07 判据 6）", () => {
  const original = window.matchMedia;
  afterEach(() => {
    if (original === undefined) {
      delete (window as unknown as { matchMedia?: unknown }).matchMedia;
    } else {
      window.matchMedia = original;
    }
  });

  it("系统声明减少动效：相机不阻尼/不自转、布局不播中间态、云噪声不漂", () => {
    expect(motionPolicy(true)).toEqual({
      damping: false,
      autoRotate: false,
      animateLayout: false,
      cloudDrift: false,
    });
  });

  it("未声明减少动效：四项运动全部恢复", () => {
    expect(motionPolicy(false)).toEqual({
      damping: true,
      autoRotate: true,
      animateLayout: true,
      cloudDrift: true,
    });
  });

  it("读的媒体查询是 (prefers-reduced-motion: reduce)", () => {
    const matchMedia = vi.fn(
      (query: string) =>
        ({
          matches: query === "(prefers-reduced-motion: reduce)",
          media: query,
        }) as MediaQueryList,
    );
    window.matchMedia = matchMedia as unknown as typeof window.matchMedia;
    expect(prefersReducedMotion()).toBe(true);
    expect(matchMedia).toHaveBeenCalledWith("(prefers-reduced-motion: reduce)");
  });

  it("matchMedia 缺失时按未开启处理", () => {
    delete (window as unknown as { matchMedia?: unknown }).matchMedia;
    expect(prefersReducedMotion()).toBe(false);
  });

  it("引擎接线：四处分派都走运动策略，不各写一份分支", () => {
    const src = readFileSync(
      resolve(process.cwd(), "src/components/GraphPage/graph-canvas-engine.ts"),
      "utf8",
    );
    expect(src).toContain("motionPolicy(prefersReducedMotion())");
    expect(src).toContain("controls.enableDamping = motion.damping");
    expect(src).toContain("controls.autoRotate = motion.autoRotate");
    expect(src).toContain("animated = p.autoLayout && motion.animateLayout");
    expect(src).toContain("clouds.update(motion.cloudDrift ? t : 0)");
  });
});
