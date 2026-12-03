# Third-party assets in the Studio UI

| Asset | Source | License |
|---|---|---|
| Barlow Regular, Medium, SemiBold (UI face) | https://github.com/jpt/barlow, copied from https://github.com/google/fonts/tree/main/ofl/barlow | SIL Open Font License 1.1 (`fonts/OFL-Barlow.txt`) |
| JetBrains Mono Regular (ids and readouts) | https://github.com/JetBrains/JetBrainsMono | SIL Open Font License 1.1 (`fonts/OFL-JetBrainsMono.txt`) |
| Lucide icons (`icons/*.svg`) | https://github.com/lucide-icons/lucide | ISC (`icons/LICENSE-lucide.txt`) |
| Game icons (`icons/game/*.svg`) | https://game-icons.net, from https://github.com/game-icons/icons | **CC BY 3.0**, https://creativecommons.org/licenses/by/3.0/ |

## Attribution required by CC BY 3.0 (game icons)

Icons by **Lorc** (https://lorcblog.blogspot.com) and **Delapouite** (https://delapouite.com),
from game-icons.net, used under CC BY 3.0. Changes: the black background square was
removed and the fill colour is set when drawn. Each file keeps a comment naming its author.
Anything that ships these icons must show this credit.

## What is not here on purpose

Icons and artwork from World of Warcraft or any other game belong to their owners and are
**not** shipped. The app lets a person import their own icon files; what they import is
their responsibility.

The fonts and icons are embedded unmodified in the binary (besides the recolouring above).
The OFL requires the license text to travel with the fonts: ship `fonts/OFL-*.txt` with any release.

The clock, date and text faces drawn by `streamdock-widgets` use the same Barlow SemiBold (`crates/streamdock-widgets/assets/Barlow-SemiBold.ttf`), under the same licence.
