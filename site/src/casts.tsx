// Recorded CLI clips (scripts/recordings), played by asciinema-player once the
// frame scrolls into view. Without JS the first clip shows as a GIF.

export const CASTS = [
  { id: "new", label: "new" },
  { id: "checkpoint", label: "checkpoint" },
  { id: "trash", label: "rm · restore" },
  { id: "ls", label: "ls · ps" },
];

export function Casts() {
  return (
    <figure data-reveal data-casts className="term m-0">
      <div className="flex flex-wrap items-center gap-x-4 gap-y-2 border-b border-rule px-4 py-3">
        <span className="flex gap-2">
          <span className="h-2.5 w-2.5 rounded-full bg-[#e8806f]/70" />
          <span className="h-2.5 w-2.5 rounded-full bg-[#e3c95e]/70" />
          <span className="h-2.5 w-2.5 rounded-full bg-[#7cc49b]/70" />
        </span>
        <span className="font-mono text-[0.72rem] text-dim">clove · command line</span>
        <span data-cast-tabs hidden className="ml-auto flex flex-wrap gap-1">
          {CASTS.map((c, i) => (
            <button
              key={c.id}
              type="button"
              data-cast={c.id}
              aria-pressed={i === 0}
              className="cast-tab cursor-pointer rounded px-2 py-1 font-mono text-[0.72rem]"
            >
              {c.label}
            </button>
          ))}
        </span>
      </div>
      <div data-cast-screen className="cast-screen">
        <noscript>
          <img
            src="/casts/new.gif"
            alt="clove new feat/login: the clone is ready in milliseconds, then npm test passes in it"
            className="block w-full"
          />
        </noscript>
      </div>
      <figcaption className="border-t border-rule px-4 py-3 font-mono text-[0.72rem] leading-[1.7] text-dim">
        Recorded on Linux (btrfs) with a small demo repo. On macOS, a cold clone of a big monorepo
        takes about a second.
      </figcaption>
    </figure>
  );
}
