# The XEN site

The website combines static demos with documentation and a workspace map built from the public GitHub repository. The browser requests these pages from the site itself. No login, third-party scripts or analytics are required.

## Boundaries

- **Documentation** at [the guide index](README.md) includes the public Markdown, change history and assets from the same commit as the map. Navigation follows the folder tree. Relative links retain their fragments; the source link opens the file at that exact commit. Local design exports and private working notes are excluded.
- **Architecture** reads workspace members, normal path dependencies, aliases and target conditions from Cargo manifests. Select a crate to view its incoming and outgoing dependencies, features, manifest and Rust sources. Positions follow dependency depth. Runtime walkthroughs are separate: each file in `docs/flows/` supplies its own steps, not dependency edges.
- **Apps** renders a directory from `docs/apps/*.md` in file-name order. A profile starts with the app name, followed by its illustration, description, integration status and public links. The [Athena profile](apps/athena.md) uses the unmodified illustration from [Athena](https://athena.axxa.dev/) (© 2026 axxa.dev). No private build files are required.
- **Try it** uses ordinary desktop programs in `site/examples/`. A visitor can copy either the complete program, the paint/event sections or the dependency table. The preview translates browser actions locally and labels them as examples of Rust events, not native input traces. No code sent by a visitor runs on a server. The text editor uses the browser's own text handling; native composition, gesture thresholds and focus behavior are tested in the engine, not inferred from the web preview.
- **Motion** has independent scenery, light, orbit, terrain and particle layers. Decorative motion stops when hidden, paused or outside the viewport. Reduced motion leaves the illustration visible and eliminates automatic travel. The kit's animated selector previews use deterministic frames of the same Rust examples through Headless.
- **Large headings** stay selectable HTML. WebGL 2 bakes the glyph faces and extrusion on layout, then projects a curved mesh while the pointer moves. Hidden or settled headings require no redraws. The text is still readable without WebGL.
- **Build**: run `npm ci --ignore-scripts` for the Worker and `npm test` to compare the graph with Cargo and verify document links. Run `python3 tools/site.py` at the repository root with Rust, the locked workspace dependencies and ImageMagick 7 to regenerate the native previews and the static map. Serve only the assets, never the workspace root. Building does not publish or tag a release.

## Keeping the reference current

The Worker checks the public main branch on demand at most once every two minutes per edge cache. When the commit changes, it reads the ZIP for that SHA and extracts manifests and documentation together. A failed refresh keeps the last complete copy and labels it **Saved copy**. That entry expires after seven days without use. For a cold cache, the deployment bundles a fallback built by `npm run reference` from the committed remote-tracking branch (or HEAD in a single-branch checkout). It never walks the local documentation folder. Refresh the browser after the check interval to see a newly pushed revision.

Changes to a guide or a workspace manifest need a push, not a website redeploy. Changes to the Worker, reader, map UI or native previews need a deploy. The live graph describes standard workspace members, directory globs and path dependencies. It is not a full Cargo resolver: compare with Cargo metadata when introducing a new manifest pattern.

The home headline uses XEN Umbra, original lettering drawn for those two lines only. Rebuild the local WOFF2 with `python3 tools/hero_font.py` (fontTools with Brotli support). The remaining headings use Plus Jakarta Sans, body text uses Space Grotesk and the wordmark uses Newsreader. Those three fonts ship locally with their SIL Open Font Licenses. The layered artwork and architecture viewer are specific to this site, not copies of application artwork or the Floorplan viewer.

## Local review and publication boundary

Use `wrangler dev --local` to serve the checked-in site with the same extensionless paths as production. Studio is a separate document at /try, not a redirect or a home-page fragment. The Solar hero paints its corona once. Its three wave profiles are redrawn on Canvas 2D with independently travelling crests and amplitude envelopes. The large WebGL headings follow pointer movement independently of the illustration and stop repainting when settled, hidden or paused. A plain file server can preview static assets but cannot render the documentation or the application directory.

When rebuilding the native previews, fetch the locked workspace dependencies first with `cargo fetch --locked`; the preview build then uses Cargo offline. The renderer runs in a separate package under `target/site-build`. It exercises every directed transition of Segments and PullSwitch and checks its deadline and final state. The lossless sheets use 41 frames per transition, at 384 × 76 pixels. The JS player interpolates time, not pixels.

Studio's window can be closed, reopened, minimized and expanded. The Code toggle hides its inspector. The instrument above the control is a browser visualization of the model, not part of the copied program. The ten standalone Rust sources are served directly as text. The architecture walkthroughs are authored explanations separate from the machine-generated package graph.

`wrangler.jsonc` serves assets from `site/`. The Worker handles `/docs` and its subpages, `/apps` and `/architecture/map.json` before static assets. For `GET /api/stars` it uses GitHub's API, then the public repository page's structured sidebar if the API fails. It checks the repository path and caches valid counts, including zero, for 600 seconds. If neither source yields a valid count the Worker returns an uncached 503. The repository link remains available.

The image for social previews is a Chromium capture of the Solar scene. The domain, preview policy and HTML routing belong to the deployment config; local validation uses `wrangler dev --local`. A build or a dry run does not publish. No Git operations are part of deploying the site.
