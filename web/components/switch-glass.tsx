"use client";

// The kit's Switch scene, with the animation inside the hit area. The Radix
// button owns the value, label, pointer events, form input and keyboard behavior.
import { useEffect, useRef } from "react";
import { drawTrack, scaleOptics } from "@/vendor/liquid-glass/dist/controls/glass/draw";
import { PRESS, pressedLens, saturate, sliderOptics, stepSpring } from "@/vendor/liquid-glass/dist/controls/glass/physics";
import { useGlassCanvas } from "@/vendor/liquid-glass/dist/controls/glass/useGlassCanvas";

const track = { w: 137, h: 60 };
const knob = { w: 81, h: 51 };
const pad = (track.h - knob.h) / 2;
const unit = 28 / track.h;
const travel = track.w - knob.w - 2 * pad;
const width = 88;
const height = 44;
const left = (width - track.w * unit) / 2;
const expanded = { w: knob.w * 1.55, h: knob.h * 1.55 };
const optics = { ...scaleOptics(sliderOptics, expanded.h / 120), refraction: 26, cornerRadius: 999 };

export function SwitchGlass({ checked, preview }: { checked: boolean; preview: number | null }) {
  const position = useRef({ x: Number(checked), v: 0 });
  const press = useRef({ x: 0, v: 0 });
  const frame = useRef<number | null>(null);
  const readBlocked = useRef(false);
  const { canvasRef, failed, invalidate } = useGlassCanvas({
    width, height, unit, cursorLight: true,
    step(dt, reduced) {
      const target = preview ?? Number(checked);
      if (reduced) {
        position.current = { x: target, v: 0 };
        press.current = { x: 0, v: 0 };
        return false;
      }
      const held = preview !== null;
      const crossing = Math.abs(position.current.x - target) > .08;
      const moving = stepSpring(position.current, target, held ? 40 : 15, held ? 1 : .7, dt);
      const growing = stepSpring(press.current, Number(held || crossing), PRESS.omega, PRESS.zeta, dt);
      return moving || growing;
    },
    draw(_bg, _fg, tokens, _theme, paint) {
      const x = position.current.x;
      paint(drawTrack, {
        x: left, y: height / 2, length: track.w * unit, height: track.h * unit,
        fillEnd: left + track.w * unit, track: tokens.track, accent: tokens.accent, fillOpacity: saturate(x),
      });
      // draw() prepares the scene before the GPU copies it. A lost context can
      // skip that copy. Only hide the CSS control once its track really exists.
      const canvas = canvasRef.current;
      if (canvas && !readBlocked.current && !canvas.hasAttribute("data-painted") && frame.current === null) {
        frame.current = requestAnimationFrame(() => {
          frame.current = null;
          const ctx = canvas.getContext("2d");
          if (!ctx || !canvas.width || !canvas.height) return;
          try {
            if (ctx.getImageData(canvas.width >> 1, canvas.height >> 1, 1, 1).data[3]) canvas.setAttribute("data-painted", "");
          } catch {
            // Some privacy settings deny canvas reads. Keep the CSS control
            // visible without retrying the blocked operation on each frame.
            readBlocked.current = true;
          }
        });
      }
      return {
        ...pressedLens(press.current.x, knob, expanded, 1, optics),
        x: left / unit + pad + knob.w / 2 + x * travel,
        y: height / (2 * unit),
        stretchX: 1, stretchY: 1, shiftX: 0,
        frostCenter: "#ffffff", frostEdge: "#e9ebef",
      };
    },
  });
  useEffect(() => {
    const canvas = canvasRef.current;
    const reset = () => {
      if (frame.current !== null) cancelAnimationFrame(frame.current);
      frame.current = null;
      canvas?.removeAttribute("data-painted");
    };
    canvas?.addEventListener("contextlost", reset);
    canvas?.addEventListener("contextrestored", invalidate);
    return () => {
      canvas?.removeEventListener("contextlost", reset);
      canvas?.removeEventListener("contextrestored", invalidate);
      reset();
    };
  }, [canvasRef, invalidate]);
  return <canvas aria-hidden="true" ref={canvasRef} hidden={failed} className="switch-glass" />;
}
