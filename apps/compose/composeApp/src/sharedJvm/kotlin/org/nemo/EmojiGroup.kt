package org.nemo

/** Emoji are plain text that the phone draws with its own font. There are no pictures, stickers or animations here. */
internal class EmojiGroup(val name: String, all: String) {
    val emoji: List<String> = all.split(' ').filter { it.isNotEmpty() }
}

internal val EMOJI_GROUPS = listOf(
    EmojiGroup(
        "Smileys",
        "😀 😃 😄 😁 😆 😅 🤣 😂 🙂 🙃 😉 😊 😇 🥰 😍 🤩 😘 😗 😚 😙 🥲 😋 😛 😜 " +
            "🤪 😝 🤑 🤗 🤭 🤫 🤔 🤐 🤨 😐 😑 😶 😏 😒 🙄 😬 😌 😔 😪 🤤 😴 😷 🤒 🤕 " +
            "🤢 🤮 🤧 🥵 🥶 🥴 😵 🤯 🤠 🥳 🥸 😎 🤓 🧐 😕 😟 🙁 😮 😯 😲 😳 🥺 😦 😧 " +
            "😨 😰 😥 😢 😭 😱 😖 😣 😞 😓 😩 😫 🥱 😤 😡 😠 🤬 😈 👿 💀 💩 🤡 👻 👽 " +
            "🤖 😺 😸 😹 😻 😼 😽 🙀 😿 😾 🙈 🙉 🙊",
    ),
    EmojiGroup(
        "People",
        "👋 🤚 ✋ 🖖 👌 🤌 🤏 ✌️ 🤞 🤟 🤘 🤙 👈 👉 👆 👇 ☝️ 👍 👎 ✊ 👊 🤛 🤜 👏 " +
            "🙌 👐 🤲 🤝 🙏 ✍️ 💅 🤳 💪 👂 👃 🧠 👀 👅 👄 👶 🧒 👦 👧 🧑 👨 👩 🧓 👴 " +
            "👵 🙍 🙅 🙆 💁 🙋 🙇 🤦 🤷 👮 🕵️ 💂 👷 🤴 👸 🎅 🧙 🧛 🧟 🚶 🏃 💃 🕺 👫 " +
            "👭 👬 💏 💑 👪 👣",
    ),
    EmojiGroup(
        "Hearts",
        "❤️ 🧡 💛 💚 💙 💜 🤎 🖤 🤍 💔 ❣️ 💕 💞 💓 💗 💖 💘 💝 💋 💯 💢 💥 💫 💦 " +
            "💨 💬 💭 💤 ✨ ⭐ 🌟 🔥 🎉 🎊 ✅ ❌ ❓ ❗ ⚠️ 🚫 ➕ ➖ ✔️ ♻️ 🔴 🟠 🟡 🟢 " +
            "🔵 🟣 ⚫ ⚪",
    ),
    EmojiGroup(
        "Animals and nature",
        "🐶 🐱 🐭 🐹 🐰 🦊 🐻 🐼 🐨 🐯 🦁 🐮 🐷 🐸 🐵 🐔 🐧 🐦 🐤 🦆 🦅 🦉 🦇 🐺 " +
            "🐗 🐴 🦄 🐝 🐛 🦋 🐌 🐞 🐜 🕷️ 🐢 🐍 🦎 🐙 🦀 🐠 🐟 🐬 🐳 🦈 🐊 🐘 🦒 🐄 " +
            "🐎 🐑 🐐 🐕 🐈 🌵 🎄 🌲 🌳 🌴 🌱 🍀 🍁 🍂 🌷 🌹 🌺 🌸 🌼 🌻 🌞 🌙 🌍 ☀️ " +
            "⛅ ☁️ 🌧️ ⛈️ ❄️ ☃️ 🌈 🌊",
    ),
    EmojiGroup(
        "Food",
        "🍏 🍎 🍐 🍊 🍋 🍌 🍉 🍇 🍓 🫐 🍒 🍑 🥭 🍍 🥥 🥝 🍅 🍆 🥑 🥦 🥒 🌶️ 🌽 🥕 " +
            "🧄 🧅 🥔 🥐 🍞 🥖 🧀 🥚 🍳 🥞 🥓 🥩 🍗 🌭 🍔 🍟 🍕 🥪 🌮 🌯 🥗 🍝 🍜 🍲 " +
            "🍣 🍤 🍚 🍦 🍩 🍪 🎂 🍰 🧁 🍫 🍬 🍭 🍯 🥛 ☕ 🍵 🥤 🍺 🍻 🥂 🍷 🥃 🍸 🍾 " +
            "🍴",
    ),
    EmojiGroup(
        "Travel and sport",
        "🚗 🚕 🚌 🚓 🚑 🚒 🚚 🚜 🏍️ 🚲 🛴 🚂 🚆 🚇 ✈️ 🚀 🚁 ⛵ 🚢 ⚓ ⛽ 🚦 🗺️ 🗽 " +
            "🗼 🏰 🏟️ 🏖️ 🏝️ 🏔️ ⛰️ 🏕️ 🏠 🏡 🏢 🏥 🏦 🏨 🏪 🏫 ⛪ 🕌 🌃 🌅 ⚽ 🏀 🏈 ⚾ " +
            "🎾 🏐 🏓 🏸 🥊 ⛸️ 🎿 🏂 🏋️ 🚴 🏊 🏄 🏆 🥇 🥈 🥉 🎯 🎮 🎲 🧩 🎭 🎨 🎬 🎤 " +
            "🎧 🎹 🥁 🎷 🎺 🎸 🎻",
    ),
    EmojiGroup(
        "Things",
        "💡 ⌚ 📱 💻 ⌨️ 🖥️ 🖨️ 📷 📹 📞 📺 📻 ⏰ ⌛ 🔋 🔌 🔦 🕯️ 💸 💵 💰 💳 💎 🔧 " +
            "🔨 🛠️ 🔩 🧲 🔪 🛡️ 💊 💉 🌡️ 🧹 🧺 🧻 🚿 🛁 🔑 🗝️ 🚪 🛋️ 🛏️ 🧸 🎁 🎈 📦 📩 " +
            "📅 📈 📉 📋 📌 📍 📎 ✂️ 📁 📚 📖 📝 ✏️ 🔍 🔒 🔓 👕 👖 👗 👟 👠 👑 🎩 🎒 " +
            "👜 👓 🕶️ 💍 ☂️",
    ),
)
