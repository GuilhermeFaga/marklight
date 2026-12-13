use crate::domain::ThemeDefinition;

// tinted-theming/schemes @ 6f92e2d42f1ecff784a7a7b2e1dc9da00a97b8b6
pub fn builtins() -> Vec<ThemeDefinition> {
    [
        (
            "catppuccin-mocha",
            "Catppuccin Mocha",
            "Catppuccin",
            [
                0x1e1e2eu32,
                0x181825,
                0x313244,
                0x45475a,
                0x585b70,
                0xcdd6f4,
                0xf5e0dc,
                0xb4befe,
                0xf38ba8,
                0xfab387,
                0xf9e2af,
                0xa6e3a1,
                0x94e2d5,
                0x89b4fa,
                0xcba6f7,
                0xf2cdcd,
            ],
        ),
        (
            "catppuccin-latte",
            "Catppuccin Latte",
            "Catppuccin",
            [
                0xeff1f5, 0xe6e9ef, 0xccd0da, 0xbcc0cc, 0xacb0be, 0x4c4f69, 0xdc8a78, 0x7287fd,
                0xd20f39, 0xfe640b, 0xdf8e1d, 0x40a02b, 0x179299, 0x1e66f5, 0x8839ef, 0xdd7878,
            ],
        ),
        (
            "tokyo-night-dark",
            "Tokyo Night Dark",
            "enkia",
            [
                0x1a1b26, 0x16161e, 0x2f3549, 0x444b6a, 0x787c99, 0xa9b1d6, 0xcbccd1, 0xd5d6db,
                0xc0caf5, 0xa9b1d6, 0x0db9d7, 0x9ece6a, 0xb4f9f8, 0x2ac3de, 0xbb9af7, 0xf7768e,
            ],
        ),
        (
            "gruvbox-dark-medium",
            "Gruvbox Dark Medium",
            "morhetz",
            [
                0x282828, 0x3c3836, 0x504945, 0x665c54, 0xbdae93, 0xd5c4a1, 0xebdbb2, 0xfbf1c7,
                0xfb4934, 0xfe8019, 0xfabd2f, 0xb8bb26, 0x8ec07c, 0x83a598, 0xd3869b, 0xd65d0e,
            ],
        ),
        (
            "nord",
            "Nord",
            "Arctic Ice Studio",
            [
                0x2e3440, 0x3b4252, 0x434c5e, 0x4c566a, 0xd8dee9, 0xe5e9f0, 0xeceff4, 0x8fbcbb,
                0xbf616a, 0xd08770, 0xebcb8b, 0xa3be8c, 0x88c0d0, 0x81a1c1, 0xb48ead, 0x5e81ac,
            ],
        ),
        (
            "dracula",
            "Dracula",
            "Zeno Rocha",
            [
                0x282a36, 0x21222c, 0x44475a, 0x6272a4, 0x9ea8c7, 0xf8f8f2, 0xf8f8f2, 0xffffff,
                0xff5555, 0xffb86c, 0xf1fa8c, 0x50fa7b, 0x8be9fd, 0xbd93f9, 0xff79c6, 0x993333,
            ],
        ),
        (
            "rose-pine",
            "Rosé Pine",
            "Rosé Pine",
            [
                0x191724, 0x1f1d2e, 0x26233a, 0x6e6a86, 0x908caa, 0xe0def4, 0xe0def4, 0x524f67,
                0xeb6f92, 0xf6c177, 0xebbcba, 0x31748f, 0x9ccfd8, 0xc4a7e7, 0xf6c177, 0x524f67,
            ],
        ),
        (
            "kanagawa",
            "Kanagawa",
            "rebelot",
            [
                0x1f1f28, 0x16161d, 0x223249, 0x54546d, 0x727169, 0xdcd7ba, 0xc8c093, 0x717c7c,
                0xc34043, 0xffa066, 0xc0a36e, 0x76946a, 0x6a9589, 0x7e9cd8, 0x957fb8, 0xd27e99,
            ],
        ),
    ]
    .into_iter()
    .map(|(id, name, author, values)| ThemeDefinition {
        id: id.into(),
        name: name.into(),
        author: author.into(),
        palette: values.map(|v| {
            let [_, r, g, b] = v.to_be_bytes();
            [r, g, b]
        }),
    })
    .collect()
}
