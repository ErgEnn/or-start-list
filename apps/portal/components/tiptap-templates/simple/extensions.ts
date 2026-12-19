import { StarterKit } from "@tiptap/starter-kit"
import { TextAlign } from "@tiptap/extension-text-align"
import { Typography } from "@tiptap/extension-typography"
import { Highlight } from "@tiptap/extension-highlight"
import { Selection } from "@tiptap/extensions"
import { HorizontalRule } from "@/components/tiptap-node/horizontal-rule-node/horizontal-rule-node-extension"

// What an info page can contain. The document is stored as Tiptap JSON and drawn on the tablets by
// a native renderer, so a new node or mark type must also be added to lib/info-pages.ts
// (test/info-pages.test.ts compares the two) and to the tablet.
export const extensions = [
  StarterKit.configure({
    horizontalRule: false,
    codeBlock: false,
    code: false,
    heading: { levels: [1, 2, 3, 4] },
    link: {
      openOnClick: false,
      enableClickSelection: true,
      // the same rule as the server's: a link it would refuse is not made
      isAllowedUri: (url) => /^(https?:\/\/|mailto:)/i.test(url),
    },
  }),
  HorizontalRule,
  TextAlign.configure({ types: ["heading", "paragraph"] }),
  Highlight.configure({ multicolor: true }),
  Typography,
  Selection,
]
