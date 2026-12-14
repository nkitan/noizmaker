/** @type {import('tailwindcss').Config} */
export default {
  darkMode: "class",
  content: ["./index.html", "./src/**/*.{ts,tsx}"],
  theme: {
    extend: {
      colors: {
        panel: "#141416",
        panel2: "#1b1b1e",
        edge: "#2a2a2e",
        play: "#3ddc68",
        amberhot: "#ff9f1a",
      },
      fontFamily: {
        sans: ["Inter", "system-ui", "Segoe UI", "Roboto", "sans-serif"],
        mono: ["JetBrains Mono", "ui-monospace", "SFMono-Regular", "Menlo", "monospace"],
      },
      boxShadow: {
        inset1: "inset 0 1px 0 rgba(255,255,255,.06), inset 0 -1px 0 rgba(0,0,0,.5)",
        pad: "0 2px 0 rgba(0,0,0,.6), inset 0 1px 0 rgba(255,255,255,.08)",
      },
      keyframes: {
        blink: { "0%,100%": { opacity: "1" }, "50%": { opacity: ".25" } },
        pulseRed: { "0%,100%": { opacity: "1" }, "50%": { opacity: ".45" } },
      },
      animation: { blink: "blink 0.7s steps(1) infinite", pulseRed: "pulseRed 0.9s ease-in-out infinite" },
    },
  },
  plugins: [],
};
