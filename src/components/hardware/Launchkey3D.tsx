import * as React from "react";
import * as THREE from "three";
import { RoundedBoxGeometry } from "three/addons/geometries/RoundedBoxGeometry.js";
import { OrbitControls } from "three/addons/controls/OrbitControls.js";
import { RoomEnvironment } from "three/addons/environments/RoomEnvironment.js";
import { useStudio, paramDef } from "@/store/useStudioStore";
import { Box } from "lucide-react";

const ENCODER_PARAMS: Record<string, string[]> = {
  looper: ["master_gain", "filter_cutoff", "filter_resonance", "chorus_mix", "delay_mix", "reverb_mix", "swing", "synth_level"],
  sampler: ["sample_start", "sample_end", "sample_pitch", "filter_cutoff", "sample_attack", "sample_release", "sample_pan", "sample_gain"],
  sequencer: ["filter_cutoff", "filter_resonance", "mod_env_amount", "amp_decay", "filter_drive", "delay_mix", "reverb_mix", "swing"],
};

type Hit = { type: "key" | "pad" | "encoder" | "transport"; index: number; action?: string };

/**
 * A modeled Launchkey-style hardware deck rendered with Three.js.
 * Pads, keys and encoders are live: they read the studio store every frame
 * and pointer interaction (click pads/keys, drag encoders) drives the same
 * store actions as the mouse UI and the real MIDI hardware.
 */
export function Launchkey3D() {
  const mountRef = React.useRef<HTMLDivElement>(null);
  const [glFailed, setGlFailed] = React.useState(false);

  React.useEffect(() => {
    const mount = mountRef.current;
    if (!mount) return;

    let renderer: THREE.WebGLRenderer;
    try {
      renderer = new THREE.WebGLRenderer({ antialias: true, alpha: true });
    } catch {
      setGlFailed(true);
      return;
    }
    renderer.setPixelRatio(Math.min(window.devicePixelRatio, 2));
    renderer.shadowMap.enabled = true;
    renderer.shadowMap.type = THREE.PCFSoftShadowMap;
    renderer.toneMapping = THREE.ACESFilmicToneMapping;
    renderer.toneMappingExposure = 1.05;
    mount.appendChild(renderer.domElement);
    renderer.domElement.style.display = "block";

    const scene = new THREE.Scene();
    const pmrem = new THREE.PMREMGenerator(renderer);
    scene.environment = pmrem.fromScene(new RoomEnvironment(), 0.04).texture;

    const camera = new THREE.PerspectiveCamera(38, 2, 0.1, 100);
    camera.position.set(7.5, 8.5, 11.5);

    const controls = new OrbitControls(camera, renderer.domElement);
    controls.target.set(0, 0.2, 0.2);
    controls.enableDamping = true;
    controls.dampingFactor = 0.08;
    controls.enablePan = false;
    controls.minDistance = 7;
    controls.maxDistance = 22;
    controls.minPolarAngle = 0.15;
    controls.maxPolarAngle = 1.3;
    controls.minAzimuthAngle = -1.2;
    controls.maxAzimuthAngle = 1.2;

    // ---- lights ----
    scene.add(new THREE.HemisphereLight(0xbdd0ff, 0x2a1d12, 0.55));
    const key = new THREE.DirectionalLight(0xffffff, 2.2);
    key.position.set(6, 10, 7);
    key.castShadow = true;
    key.shadow.mapSize.set(2048, 2048);
    key.shadow.camera.left = -9; key.shadow.camera.right = 9;
    key.shadow.camera.top = 7; key.shadow.camera.bottom = -7;
    key.shadow.bias = -0.0004;
    scene.add(key);
    const rim = new THREE.PointLight(0xff9a3c, 12, 30);
    rim.position.set(-8, 3, -6);
    scene.add(rim);

    // ---- ground ----
    const ground = new THREE.Mesh(
      new THREE.CircleGeometry(16, 48),
      new THREE.MeshStandardMaterial({ color: 0x131316, roughness: 0.95, metalness: 0 }),
    );
    ground.rotation.x = -Math.PI / 2;
    ground.receiveShadow = true;
    scene.add(ground);

    const device = new THREE.Group();
    scene.add(device);

    const bodyMat = new THREE.MeshStandardMaterial({ color: 0x232328, roughness: 0.55, metalness: 0.25 });
    const body = new THREE.Mesh(new RoundedBoxGeometry(12, 0.55, 4.4, 4, 0.12), bodyMat);
    body.position.y = 0.28;
    body.castShadow = true;
    body.receiveShadow = true;
    device.add(body);

    // corner screws
    const screwMat = new THREE.MeshStandardMaterial({ color: 0x9aa0a8, roughness: 0.35, metalness: 0.9 });
    for (const [sx, sz] of [[-5.7, -1.95], [5.7, -1.95], [-5.7, 1.95], [5.7, 1.95]] as const) {
      const s = new THREE.Mesh(new THREE.CylinderGeometry(0.055, 0.055, 0.03, 20), screwMat);
      s.position.set(sx, 0.57, sz);
      device.add(s);
    }

    const topY = 0.56;

    // ---- OLED screen with live CanvasTexture ----
    const oledCanvas = document.createElement("canvas");
    oledCanvas.width = 512; oledCanvas.height = 160;
    const octx = oledCanvas.getContext("2d")!;
    const oledTex = new THREE.CanvasTexture(oledCanvas);
    oledTex.colorSpace = THREE.SRGBColorSpace;
    const oledBezel = new THREE.Mesh(
      new RoundedBoxGeometry(2.5, 0.07, 0.95, 2, 0.03),
      new THREE.MeshStandardMaterial({ color: 0x0b0b0d, roughness: 0.4, metalness: 0.4 }),
    );
    oledBezel.position.set(-4.45, topY + 0.02, -1.35);
    device.add(oledBezel);
    const oled = new THREE.Mesh(
      new THREE.PlaneGeometry(2.3, 0.72),
      new THREE.MeshBasicMaterial({ map: oledTex }),
    );
    oled.rotation.x = -Math.PI / 2;
    oled.position.set(-4.45, topY + 0.062, -1.35);
    device.add(oled);

    // brand plate
    const brandCanvas = document.createElement("canvas");
    brandCanvas.width = 1024; brandCanvas.height = 96;
    const bctx = brandCanvas.getContext("2d")!;
    bctx.clearRect(0, 0, 1024, 96);
    bctx.font = "600 52px system-ui, sans-serif";
    bctx.fillStyle = "rgba(220,225,235,0.85)";
    bctx.textAlign = "center";
    bctx.fillText("LAUNCHKEY MINI 25", 512, 62);
    const brandTex = new THREE.CanvasTexture(brandCanvas);
    brandTex.colorSpace = THREE.SRGBColorSpace;
    const brand = new THREE.Mesh(
      new THREE.PlaneGeometry(2.6, 0.24),
      new THREE.MeshBasicMaterial({ map: brandTex, transparent: true }),
    );
    brand.rotation.x = -Math.PI / 2;
    brand.position.set(-4.45, topY + 0.006, -0.55);
    device.add(brand);

    // ---- encoders ----
    const encoders: THREE.Group[] = [];
    const encMat = new THREE.MeshStandardMaterial({ color: 0x3a3a41, roughness: 0.45, metalness: 0.55 });
    const encRingMat = new THREE.MeshStandardMaterial({ color: 0xff9a3c, emissive: 0xff9a3c, emissiveIntensity: 0.55, roughness: 0.4 });
    for (let i = 0; i < 8; i++) {
      const g = new THREE.Group();
      const knob = new THREE.Mesh(new THREE.CylinderGeometry(0.17, 0.19, 0.22, 28), encMat);
      knob.castShadow = true;
      knob.userData.hit = { type: "encoder", index: i } as Hit;
      g.add(knob);
      const pointer = new THREE.Mesh(new THREE.BoxGeometry(0.035, 0.05, 0.14), encRingMat);
      pointer.position.set(0, 0.12, -0.1);
      g.add(pointer);
      const ring = new THREE.Mesh(new THREE.TorusGeometry(0.26, 0.015, 8, 40), encRingMat);
      ring.rotation.x = Math.PI / 2;
      ring.position.y = -0.08;
      g.add(ring);
      g.position.set(-2.35 + i * 0.62, topY + 0.12, -1.35);
      device.add(g);
      encoders.push(g);
    }

    // ---- transport buttons (top right) ----
    const transports: THREE.Mesh[] = [];
    const tDefs = [
      { action: "stop", color: 0x8a8f98, x: 3.15 },
      { action: "play", color: 0x2fae5f, x: 3.85 },
      { action: "rec", color: 0xd43a3a, x: 4.55 },
    ];
    for (const td of tDefs) {
      const m = new THREE.Mesh(
        new RoundedBoxGeometry(0.5, 0.14, 0.42, 2, 0.04),
        new THREE.MeshStandardMaterial({ color: td.color, roughness: 0.45, metalness: 0.15, emissive: td.color, emissiveIntensity: 0.06 }),
      );
      m.position.set(td.x, topY + 0.07, -1.35);
      m.castShadow = true;
      m.userData.hit = { type: "transport", index: 0, action: td.action } as Hit;
      device.add(m);
      transports.push(m);
    }

    // ---- pads 2x8 ----
    const pads: THREE.Mesh[] = [];
    const padGeo = new RoundedBoxGeometry(0.56, 0.16, 0.56, 3, 0.06);
    for (let i = 0; i < 16; i++) {
      const row = i < 8 ? 0 : 1;
      const col = i % 8;
      const mat = new THREE.MeshStandardMaterial({ color: 0x1b1b1f, roughness: 0.6, metalness: 0.05, emissive: 0x000000, emissiveIntensity: 1 });
      const p = new THREE.Mesh(padGeo, mat);
      p.position.set(1.15 + col * 0.66, topY + 0.08, -0.62 + row * 0.72);
      p.castShadow = true;
      p.userData.hit = { type: "pad", index: i } as Hit;
      p.userData.baseY = p.position.y;
      device.add(p);
      pads.push(p);
    }

    // pitch / mod strips (left of keys)
    const stripMat = new THREE.MeshStandardMaterial({ color: 0x17171a, roughness: 0.7 });
    for (const sx of [-5.55, -5.08]) {
      const strip = new THREE.Mesh(new RoundedBoxGeometry(0.3, 0.06, 1.9, 2, 0.02), stripMat);
      strip.position.set(sx, topY + 0.03, 1.05);
      device.add(strip);
    }

    // ---- 25 keys (C..C, two octaves + 1) ----
    const keys: THREE.Mesh[] = [];
    const whites: number[] = [];
    const isBlack = (semi: number) => [1, 3, 6, 8, 10].includes(semi % 12);
    for (let i = 0; i < 25; i++) if (!isBlack(i)) whites.push(i);
    const keyAreaX0 = -4.55, keySpan = 10.1;
    const ww = keySpan / whites.length;
    const whiteMat = new THREE.MeshStandardMaterial({ color: 0xe8e6df, roughness: 0.35, metalness: 0.02 });
    const blackMat = new THREE.MeshStandardMaterial({ color: 0x141416, roughness: 0.4, metalness: 0.1 });
    let wi = 0;
    for (let i = 0; i < 25; i++) {
      const black = isBlack(i);
      let x: number;
      if (black) {
        x = keyAreaX0 + wi * ww;
      } else {
        x = keyAreaX0 + (wi + 0.5) * ww;
        wi++;
      }
      const geo = black
        ? new RoundedBoxGeometry(ww * 0.58, 0.3, 0.85, 2, 0.03)
        : new RoundedBoxGeometry(ww * 0.94, 0.22, 1.75, 2, 0.03);
      const m = new THREE.Mesh(geo, black ? blackMat : whiteMat);
      m.position.set(x, topY + (black ? 0.2 : 0.1), black ? 0.62 : 1.08);
      m.castShadow = true;
      m.userData.hit = { type: "key", index: i } as Hit;
      m.userData.baseY = m.position.y;
      device.add(m);
      keys.push(m);
    }

    // ---- interaction ----
    const ray = new THREE.Raycaster();
    const ndc = new THREE.Vector2();
    const hitMeshes: THREE.Object3D[] = [...pads, ...keys, ...transports, ...encoders.map(g => g.children[0])];
    let dragEnc: { index: number; startY: number; startVal: number } | null = null;
    let pressedKey = -1;
    let pressedPad = -1;

    const pick = (ev: PointerEvent): Hit | null => {
      const r = renderer.domElement.getBoundingClientRect();
      ndc.set(((ev.clientX - r.left) / r.width) * 2 - 1, -((ev.clientY - r.top) / r.height) * 2 + 1);
      ray.setFromCamera(ndc, camera);
      const hits = ray.intersectObjects(hitMeshes, false);
      return hits.length ? (hits[0].object.userData.hit as Hit) : null;
    };

    const onDown = (ev: PointerEvent) => {
      const hit = pick(ev);
      if (!hit) return;
      const s = useStudio.getState();
      if (hit.type === "encoder") {
        const ids = ENCODER_PARAMS[s.mode];
        const id = ids[hit.index];
        controls.enabled = false;
        dragEnc = { index: hit.index, startY: ev.clientY, startVal: s.params[id] ?? paramDef(id).def };
        renderer.domElement.setPointerCapture(ev.pointerId);
        return;
      }
      controls.enabled = false;
      if (hit.type === "key") {
        pressedKey = hit.index;
        s.noteOn(s.octave * 12 + 12 + hit.index, 100);
      } else if (hit.type === "pad") {
        pressedPad = hit.index;
        const i = hit.index;
        if (ev.shiftKey) {
          if (s.mode === "sampler") s.armResample(i);
          else if (s.mode === "looper" && i >= 8) s.looperAction(i - 8, "clear");
        } else if (s.mode === "sampler") s.triggerPad(i);
        else if (s.mode === "looper") s.looperAction(i < 8 ? i : i - 8, i < 8 ? "armRecord" : "mute");
        else {
          const c = s.selectedChannel;
          const cur = s.patterns[s.activePattern][c].steps[i].active;
          s.setStep(c, i, { active: !cur });
        }
      } else if (hit.type === "transport") {
        if (hit.action === "play") s.togglePlay();
        else if (hit.action === "stop") s.setPlaying(false);
        else if (hit.action === "rec") {
          if (s.mode === "looper") s.looperAction(0, "armRecord");
          else if (s.mode === "sequencer") s.setRecording(!s.recording);
          else s.armResample(s.selectedPad);
        }
      }
    };
    const onMove = (ev: PointerEvent) => {
      if (dragEnc) {
        const s = useStudio.getState();
        const id = ENCODER_PARAMS[s.mode][dragEnc.index];
        const d = paramDef(id);
        const range = d.max - d.min;
        const fine = ev.shiftKey ? 0.2 : 1;
        s.setParam(id, dragEnc.startVal - ((ev.clientY - dragEnc.startY) / 180) * range * fine);
        return;
      }
      const hit = pick(ev);
      renderer.domElement.style.cursor = hit ? "pointer" : "grab";
    };
    const onUp = (ev: PointerEvent) => {
      const s = useStudio.getState();
      if (pressedKey >= 0) { s.noteOff(s.octave * 12 + 12 + pressedKey); pressedKey = -1; }
      if (pressedPad >= 0) {
        if (s.mode === "sampler") s.releasePad(pressedPad);
        pressedPad = -1;
      }
      dragEnc = null;
      controls.enabled = true;
      try { renderer.domElement.releasePointerCapture(ev.pointerId); } catch { /* noop */ }
    };
    renderer.domElement.addEventListener("pointerdown", onDown);
    renderer.domElement.addEventListener("pointermove", onMove);
    renderer.domElement.addEventListener("pointerup", onUp);
    renderer.domElement.addEventListener("pointercancel", onUp);

    // ---- OLED drawing ----
    let oledSig = "";
    let oledLast = 0;
    const drawOled = (now: number) => {
      const s = useStudio.getState();
      const t = s.telemetry;
      const sig = `${s.bpm}|${t.bar}.${t.beat}|${s.mode}|${s.selectedPad}|${s.selectedChannel}|${t.currentStep}|${s.playing}|${s.recording}`;
      if (sig === oledSig || now - oledLast < 140) return;
      oledLast = now;
      oledSig = sig;
      const c = octx;
      c.fillStyle = "#050807";
      c.fillRect(0, 0, 512, 160);
      c.fillStyle = "#ffb84d";
      c.font = "700 44px ui-monospace, monospace";
      c.fillText("NOIZMAKER", 18, 48);
      c.font = "500 34px ui-monospace, monospace";
      c.fillStyle = "#e8e4d8";
      c.fillText(`${s.bpm} BPM`, 18, 98);
      c.font = "500 28px ui-monospace, monospace";
      c.fillStyle = "#9fd8a8";
      c.fillText(`BAR ${t.bar + 1}.${t.beat + 1}  ${s.mode.toUpperCase()}${s.recording ? " REC" : ""}`, 18, 138);
      c.fillStyle = s.recording ? "#f87171" : s.playing ? "#57e389" : "#5a625f";
      c.beginPath();
      c.arc(470, 42, 14, 0, Math.PI * 2);
      c.fill();
      oledTex.needsUpdate = true;
    };

    // ---- per-frame live sync ----
    const padColor = new THREE.Color();
    const tmp = new THREE.Color();
    const syncScene = (nowSec: number) => {
      const s = useStudio.getState();
      const t = s.telemetry;
      const flash = 0.55 + 0.45 * Math.sin(nowSec * (Math.PI * 2 * (s.bpm / 60)));
      const pulse = 0.5 + 0.5 * Math.sin(nowSec * (Math.PI * 2 * (s.bpm / 60)));

      for (let i = 0; i < 16; i++) {
        const m = pads[i].material as THREE.MeshStandardMaterial;
        let r = 0, g = 0, b = 0, inten = 0.25;
        if (s.mode === "looper") {
          const tr = i % 8;
          const st = t.looperStates[tr] ?? "empty";
          if (st === "playing") { g = 1; inten = 1.6; }
          else if (st === "armed") { r = 1; inten = 0.4 + flash * 1.8; }
          else if (st === "recording" || st === "overdubbing") { r = 1; inten = 0.5 + pulse * 1.8; }
          else if (st === "muted") { r = 1; g = 0.62; inten = 1.2; }
          if (i >= 8 && st !== "playing" && st !== "muted") { r = g = b = 0; inten = 0.25; }
        } else if (s.mode === "sampler") {
          if (t.resamplingPad === i) { r = 1; inten = 0.4 + flash * 2; }
          else if (s.pads[i]?.loaded) { g = 1; inten = i === s.selectedPad ? 2.0 : 1.1; if (i === s.selectedPad) { r = 0.75; g = 0.65; } }
          else if (i === s.selectedPad) { r = 1; g = 0.62; inten = 0.35 + pulse * 0.7; }
        } else {
          const ch = s.patterns[s.activePattern]?.[s.selectedChannel];
          const step = ch?.steps[i];
          const isCur = t.currentStep >= 0 && (t.currentStep % 16) === i && s.seqEnabled;
          if (isCur) { r = g = b = 1; inten = 2.2; }
          else if (step?.active) { r = 1; g = 0.62; b = 0.12; inten = 1.5; }
          else if (i % 4 === 0) { b = 0.35; inten = 0.5; }
        }
        padColor.setRGB(r, g, b);
        m.emissive.copy(padColor);
        m.emissiveIntensity = inten;
        m.color.copy(tmp.setRGB(0.1 + r * 0.12, 0.1 + g * 0.12, 0.1 + b * 0.12));
        pads[i].position.y = (pads[i].userData.baseY as number) - (pressedPad === i ? 0.045 : 0);
      }

      // keys
      const base = s.octave * 12 + 12;
      for (let i = 0; i < keys.length; i++) {
        const active = s.activeNotes.includes(base + i);
        keys[i].position.y = (keys[i].userData.baseY as number) - (active ? 0.05 : 0);
      }

      // encoders
      const ids = ENCODER_PARAMS[s.mode];
      for (let i = 0; i < 8; i++) {
        const id = ids[i];
        const d = paramDef(id);
        const v = s.params[id] ?? d.def;
        const norm = (v - d.min) / Math.max(1e-6, d.max - d.min);
        encoders[i].rotation.y = THREE.MathUtils.lerp(2.35, -2.35, THREE.MathUtils.clamp(norm, 0, 1));
      }

      // transport glow
      const play = transports[1].material as THREE.MeshStandardMaterial;
      play.emissiveIntensity = s.playing ? 1.4 : 0.08;
      const rec = transports[2].material as THREE.MeshStandardMaterial;
      rec.emissiveIntensity = (s.recording || s.looperTracks.some(x => x.state === "recording" || x.state === "armed")) ? 0.6 + pulse * 1.6 : 0.08;

      // subtle idle sway when nobody interacts (controls wake it via damping anyway)
      drawOled(nowSec * 1000);
    };

    const resize = () => {
      const w = mount.clientWidth || 2, h = mount.clientHeight || 2;
      renderer.setSize(w, h);
      camera.aspect = w / h;
      camera.updateProjectionMatrix();
      // Fit the 12-unit device into an ultra-wide/short panel: vertical fit dominates.
      const tanHalf = Math.tan(THREE.MathUtils.degToRad(camera.fov / 2));
      const fitH = 5.4 / (2 * tanHalf);
      const fitW = 15.5 / camera.aspect / (2 * tanHalf);
      const dist = THREE.MathUtils.clamp(Math.max(fitH, fitW), 7.5, 26);
      const dir = camera.position.clone().sub(controls.target);
      if (dir.lengthSq() < 1e-6) dir.set(0.45, 0.5, 0.75);
      dir.normalize();
      camera.position.copy(controls.target).addScaledVector(dir, dist);
    };
    resize();
    const ro = new ResizeObserver(resize);
    ro.observe(mount);

    let raf = 0;
    const loop = (ms: number) => {
      raf = requestAnimationFrame(loop);
      controls.update();
      syncScene(ms / 1000);
      renderer.render(scene, camera);
    };
    raf = requestAnimationFrame(loop);

    return () => {
      cancelAnimationFrame(raf);
      ro.disconnect();
      renderer.domElement.removeEventListener("pointerdown", onDown);
      renderer.domElement.removeEventListener("pointermove", onMove);
      renderer.domElement.removeEventListener("pointerup", onUp);
      renderer.domElement.removeEventListener("pointercancel", onUp);
      controls.dispose();
      scene.traverse(o => {
        const mesh = o as THREE.Mesh;
        if (mesh.geometry) mesh.geometry.dispose();
        const mat = (mesh as THREE.Mesh).material as THREE.Material | THREE.Material[] | undefined;
        if (Array.isArray(mat)) mat.forEach(m => m.dispose());
        else if (mat) mat.dispose();
      });
      oledTex.dispose();
      brandTex.dispose();
      pmrem.dispose();
      renderer.dispose();
      mount.removeChild(renderer.domElement);
    };
  }, []);

  return (
    <div className="instrument-panel relative h-full w-full overflow-hidden">
      <div className="pointer-events-none absolute left-3 top-2 z-10 flex items-center gap-1.5">
        <Box className="h-3.5 w-3.5 text-amber-400" />
        <span className="faceplate-label">Launchkey Mini 25 MK4 · 3D Deck</span>
      </div>
      <div className="bordered-hint pointer-events-none absolute bottom-2 left-3 z-10 font-mono text-[10px] text-zinc-500">
        drag to orbit · scroll to zoom · click pads &amp; keys · drag encoders (Shift = fine)
      </div>
      {glFailed ? (
        <div className="absolute inset-0 flex items-center justify-center">
          <span className="faceplate-label">3D unavailable — WebGL not supported by this display driver (2D pads below still work)</span>
        </div>
      ) : (
        <div ref={mountRef} className="absolute inset-0 cursor-grab" />
      )}
    </div>
  );
}
