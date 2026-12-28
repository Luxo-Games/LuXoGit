---
tags:
  - luxogit
  - index
---
# ![[LuXoGit cup.svg|60]] LuXoGit

This vault describes the design of LuXoGit, a Git client built in Rust. Follow branch history, select a commit to inspect its files, or drop one branch on another to choose a merge or rebase.

![[Full workspace 2x.png]]

Click the amber **Working Changes** row to open the [[Commit panel]] alongside the graph. The blue row shows the selected commit on `feature/share`. The green checkmark identifies `main`, the branch still checked out. [[Workspace layouts#Browse history|Hide the inspector]] to give the graph more room.

[[Workspace layouts|Explore layouts]]　·　[[Workspace layouts#Repository tabs|Switch repositories]]　·　[[Workspace layouts#Graph curves|Choose graph curves]]　·　[[Workspace layouts#Commit row height|Adjust row height]]　·　[[Merge walkthrough.canvas|Walk through a merge]]　·　[[The Folio merge|Read the example]]

**[Open the interactive mockup](Prototype/LuXoGit.html)** · [Try the conflict editor](Prototype/LuXoGit.html#resolve) · [[Workspace layouts#Try the mockup|Try a merge]] · [[Workspace layouts#Lane spacing|Adjust lane spacing]]

[[History and files#File viewer|Open and edit a file]] · [Stage lines and hunks](Prototype/LuXoGit.html#stage) · [Try a clean merge](Prototype/LuXoGit.html#clean) · [[Top toolbar#Push destination|Push to origin/main]]

## Design notes

**History**　[[History and files]] · [[Graph columns]] · [[Branch indicators]] · [[File list]]

**Repositories**　[[Workspace layouts#Open or clone a repository|Open or clone]] · [[Workspace layouts#Clone location|Clone location]] · [[Hosting accounts]] · [Try account settings](Prototype/LuXoGit.html#accounts) · [Switch push accounts](Prototype/LuXoGit.html#push)

**Actions**　[[Top toolbar]] · [[Checkout]] · [[Drag and drop]] · [[Commit panel]] · [[Commit panel#Commit or Commit & Push|Commit & Push]]

**Integration**　[[Merge preview]] · [[Rebase preview]] · [[Conflict editor]] · [[Recovery and interruption]]

**Product**　[[Product brief]] · [[Desktop feature roadmap|Desktop features and verification]] · [[Branch management|Branch cleanup]] · [[Visual identity]] · [[Decision log]]

**Engineering**　[[Desktop parity|Desktop and mockup comparison]] · [[Delivery plan#Start implementation|Start implementation]] · [[Rust architecture]] · [[Delivery plan]] · [[Linux build|Linux build checklist]] · [[Desktop updates]] · [[Acceptance scenarios]] · [[Git glossary]]

**Graph performance**　[[Rust architecture#Windows graph performance|Implementation findings]] · [[Working set and frame pacing#Findings|Latest G4 results]] · [[Working set and frame pacing#Repeat on Windows|Repeat the tests]]

The screens are design mockups. The [[Decision log#Confirmed direction|decision log]] separates confirmed requests from proposed defaults.
