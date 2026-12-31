---
tags:
  - luxogit/product
  - design
---
[[Start Here]]  /  [[Workspace layouts]]  /  [[Decision log]]

# Visual identity

**The cup with two leaves is LuXoGit’s logo.** Use the supplied artwork beside the name in this vault. In the desktop workspace the cup stands at the left of the [[Workspace layouts#Repository tabs|repository tabs]].

![[Cup palette.svg]]

## Artwork

LUXO Games reserves the LuXoGit name, logo and original artwork. See [artwork permissions](../../RIGHTS.md#artwork-and-branding) for builds, redistribution and forks.

[[LuXoGit cup.svg|Open the original transparent vector]]. This is `Final Files/SVG/Final-05.svg` from `LuxoLogo.zip`, preserved byte for byte. It contains the cup, handle and leaves with the original gradients. Use the same proportions and transparent background on dark and light surfaces.

In the 1200-pixel mockups the cup occupies a 47 × 45 slot, including its original margins. Leave the space around the leaves clear. Before packaging desktop icons, check the handle, rim and two leaves at 16, 24 and 32 pixels. The vector is the source for those future exports.

## How color carries through a merge

The swatches come from the artwork. The dark interface uses lighter, softer versions for small marks and labels. Keep the brightest colors on the graph, selected controls and the action that moves work forward.

| Color | Where to use it | Second cue |
| --- | --- | --- |
| Rim blue `#059BF4` | Selected row edge and incoming branch line | Highlighted row and source name |
| Handle teal `#02CB9D` | Primary action, active navigation item and file view | Verb on the button, icon and underline |
| Cup green `#05CA03` | Checked-out branch and current side of a merge | Checkmark, ring and current branch name |
| Leaf lime `#A5CA03` | Additional branch lanes, such as `docs/keys` | Named ref and a continuous path to its parent |

In [[The Folio merge]], **Print** stays green and **Share** stays blue from the branch comparison through the [[Conflict editor|editable result]]. In a file diff, plus and minus signs mark additions and removals. Use amber for warnings and modified files, and coral for removals so neither can be mistaken for a branch instruction.

## Branch symbols

The cup identifies LuXoGit. Inside a branch label, a laptop identifies local branches and the repository owner’s round avatar identifies remotes. Keep each author portrait beside the name in the [[Graph columns|Author column]]. Use the [[Branch indicators|branch guide]] for paired tips, divergence and the globe fallback.

## Reading surfaces

The mockups use charcoal `#171A21` for history, `#1C2028` for details and `#20252E` for the toolbar. Separate panes with a single line. Avoid boxes around individual commands and metadata. Neutral text carries the subjects, IDs and times. Use a single highlight across a selected row.

The graph uses `#54D791` for the checked-out line, `#55B5FF` for incoming work and `#B5D663` for the extra lane. Use teal `#42D7B6` with dark text for the primary action. Keep gradients in the cup. A light theme can darken text and strokes while preserving the original artwork.

The selected revision and the checked-out revision may differ. Test the screen in grayscale by finding the checked branch, reading the selected ID and identifying the merge destination without relying on color.
