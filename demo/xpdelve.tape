Output docs/assets/xpdelve.gif

Require target/release/xpdelve
Require crossplane

Set Shell "zsh"
Set FontSize 18
Set Width 1600
Set Height 860
Set Framerate 18
Set TypingSpeed 45ms
Set CursorBlink false
Set Theme {"name":"Catppuccin Mocha","black":"#45475a","red":"#f38ba8","green":"#a6e3a1","yellow":"#f9e2af","blue":"#89b4fa","magenta":"#cba6f7","cyan":"#94e2d5","white":"#bac2de","brightBlack":"#585b70","brightRed":"#f38ba8","brightGreen":"#a6e3a1","brightYellow":"#f9e2af","brightBlue":"#89b4fa","brightMagenta":"#cba6f7","brightCyan":"#94e2d5","brightWhite":"#a6adc8","background":"#1e1e2e","foreground":"#cdd6f4","selection":"#585b70","cursor":"#f5e0dc"}

Hide
Type "target/release/xpdelve --kubeconfig target/demo/kubeconfig --no-update-check"
Enter
Wait+Screen@30s /[1-9][0-9]* available/
Show
Sleep 2.5s

# Step through the expansion levels: kinds, roots, nested XRs, everything.
Type "["
Sleep 1.5s
Type "]"
Sleep 1s
Type "]"
Sleep 1s
Type "]"
Sleep 2.5s

# Keep only the XRs that have a newer revision, plus their ancestors.
Type "v"
Sleep 3s

# Mark every upgrade, review it, apply it, and watch the rows catch up.
Type "a"
Sleep 1.5s
Type "u"
Sleep 3s
Enter
Type "v"
Sleep 4s

# Pause one nested XR under each root (back at the nested level), then move off them so the peach shows.
Type "["
Sleep 1s
Type "g"
Down 2
Space
Down 3
Space
Sleep 1.5s
Type "p"
Sleep 3s
Type "g"
Down 1
Sleep 3s

# Open the highlighted root's trace, then return to the overview.
Type "t"
Wait+Screen@20s /ns:xpdelve-demo/
Wait+Screen@20s /xpdelve-demo-web/
Sleep 3s
Escape
Sleep 3s
