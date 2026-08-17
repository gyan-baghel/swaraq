/**
 * The Swaraq waveform, drawn in `currentColor`.
 *
 * The rounded tile from the app icon is deliberately absent here. A launcher
 * icon needs a container to hold its own against neighbouring icons; inside our
 * own title bar there is nothing to compete with, so the container only costs
 * contrast — and a fixed dark tile vanishes against a dark surface.
 *
 * Inheriting the text colour means the mark tracks the theme for free and can
 * never clash with a future palette. `public/swaraq.svg` keeps the full tile
 * for the OS icon, the favicon and the marketing site, where it belongs.
 *
 * The viewBox is cropped to the glyph's stroked bounds — the path spans
 * x 108…404 and y 182…314, plus half of the 46-unit stroke on every side — so
 * the mark fills the box instead of floating in the icon's original padding.
 */
export default function Logo({ className = "" }: { className?: string }) {
  return (
    <svg
      viewBox="85 159 342 178"
      fill="none"
      stroke="currentColor"
      strokeWidth={46}
      strokeLinecap="round"
      strokeLinejoin="round"
      aria-hidden="true"
      className={className}
    >
      <path d="M108 256l50-58 50 116 50-132 50 132 50-116 46 58" />
    </svg>
  );
}
