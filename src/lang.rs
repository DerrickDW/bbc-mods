//! Display translations only. English keys, saved identifiers and user data stay unchanged.
use std::borrow::Cow;
use std::collections::HashMap;
use std::ffi::{CStr, CString};
use std::path::PathBuf;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU8, Ordering};

use crate::lang_table::{ZH_EN, ZH_EN_TEMPLATES};

/// Automatic leaves Custom Radio on the game's language and all other UI in English.
const AUTO: u8 = 0;
const ZH: u8 = 1;
const EN: u8 = 2;
static LANG: AtomicU8 = AtomicU8::new(AUTO);

pub fn mode() -> u8 {
    LANG.load(Ordering::Relaxed)
}

pub fn is_zh() -> bool {
    mode() == ZH
}

fn lang_file() -> Option<PathBuf> {
    Some(crate::switches::resolved_ini_path()?.with_file_name("bbc-language.txt"))
}

fn parse_mode(s: &str) -> u8 {
    match s.trim().to_ascii_lowercase().as_str() {
        "en" => EN,
        "zh" => ZH,
        _ => AUTO,
    }
}

pub fn load() {
    let choice = lang_file().and_then(|p| std::fs::read_to_string(p).ok());
    LANG.store(parse_mode(choice.as_deref().unwrap_or_default()), Ordering::Relaxed);
}

fn save(index: usize) {
    let (mode, contents) = match index {
        1 => (ZH, "zh\n"),
        2 => (EN, "en\n"),
        _ => (AUTO, "auto\n"),
    };
    LANG.store(mode, Ordering::Relaxed);
    if let Some(path) = lang_file()
        && let Err(e) = std::fs::write(&path, contents)
    {
        tracing::warn!("Could not save interface language: {e}");
    }
}

fn exact_map() -> &'static HashMap<&'static str, &'static str> {
    static M: OnceLock<HashMap<&'static str, &'static str>> = OnceLock::new();
    M.get_or_init(|| ZH_EN.iter().chain(EXTRA_EXACT).map(|&(zh, en)| (en, zh)).collect())
}

static EXTRA_EXACT: &[(&str, &str)] = &[
    ("中性基线", "Neutral baseline"),
    ("内置起始预设不能重命名", "built-in starter presets cannot be renamed"),
    ("预设名称不能为空", "preset name cannot be empty"),
    ("面部预设名称不能为空", "face preset name cannot be empty"),
    ("模组设置", "Mod Settings"),
    ("上耳（右）", "Upper Ear (Right)"),
    ("上耳（左）", "Upper Ear (Left)"),
    ("保存新身材预设（输入名称）", "Save New Body Preset (Type Name)"),
    ("保存新面部预设（输入名称）", "Save New Face Preset (Type Name)"),
    (
        "删除自定义预设（请选择自定义预设）",
        "Delete Custom Preset (Select Custom)",
    ),
    ("删除面部预设（请选择已保存的）", "Delete Face Preset (Select Saved)"),
    ("唇妆", "Lips"),
    ("唇彩", "Lip Gloss"),
    ("唇部穿孔", "Lip Piercing"),
    ("头部 / 颈部纹身", "Head / Neck Tattoo"),
    ("妆容预设", "Makeup Preset"),
    ("开（极端）", "ON (Extreme)"),
    ("当前", "Current"),
    ("手指甲", "Fingernails"),
    ("手部 / 手指纹身", "Hand / Finger Tattoo"),
    ("新身材预设", "New Body Preset"),
    ("新面部预设", "New Face Preset"),
    ("清除所有妆容（按移除）", "Clear All Makeup (Remove)"),
    ("牙齿 / 牙套", "Teeth / Grills"),
    ("眉部穿孔（右）", "Eyebrow Piercing (R)"),
    ("眉部穿孔（左）", "Eyebrow Piercing (L)"),
    ("睫毛颜色", "Eyelash Color"),
    ("移除所有体毛（光滑）", "Remove All Body Hair (Smooth)"),
    ("肤色", "Skin Tone"),
    ("胡须颜色", "Facial Hair Color"),
    ("胸部 / 腹部纹身", "Chest / Stomach Tattoo"),
    ("脚趾甲", "Toenails"),
    ("自定义", "Custom"),
    (
        "重命名身材预设（请选择自定义预设）",
        "Rename Body Preset (Select Custom)",
    ),
    ("重命名面部预设（请先保存一个）", "Rename Face Preset (Save One First)"),
    ("鼻部穿孔", "Nose Piercing"),
    ("语言", "Language"),
    ("界面语言", "Interface Language"),
    ("自动（英文，电台跟随游戏）", "Default (English, radio follows game)"),
    (
        "选择界面语言。自动模式保留游戏的电台语言。",
        "Choose the interface language. Default keeps the radio in the game language.",
    ),
    ("在 Jack of Hearts 打卡上班", "Clock In at Jack of Hearts"),
    ("在 Delights Cabaret 打卡上班", "Clock In at Delights Cabaret"),
    ("在 NINE1NINE 打卡上班", "Clock In at NINE1NINE"),
    ("回到舞池", "Return to Floor"),
    ("开始笼舞表演", "Start Cage Show"),
    ("下一个笼舞动作", "Next Cage Dance"),
    ("上台跳舞", "Dance on Stage"),
    (
        "脱衣舞俱乐部 VIP 特殊服务（Jason）",
        "Strip Club VIP Happy Ending (Jason)",
    ),
    ("按住接受特殊服务（免费）", "Hold for Happy Ending (Free)"),
    ("关", "Off"),
    ("开", "On"),
    ("表情动作", "EMOTES"),
    ("电锯", "Chainsaw"),
    ("手柄按键绑定", "CONTROLLER KEYBINDS"),
    ("键盘与鼠标按键绑定", "KEYBOARD & MOUSE KEYBINDS"),
    ("显示按键绑定", "SHOW KEYBINDS"),
    ("按键绑定", "KEYBINDS"),
    ("Jason 身材预设", "Jason Body Presets"),
    (
        "关闭后保留 Jason 在游戏中的体型和肌肉水平。仍会保留已选择的预设并应用面部调整。",
        "Turn off to keep Jason's in-game physique and muscle level. His saved preset stays selected and face edits still apply.",
    ),
    ("自由移动场景", "Free Scene Movement"),
    (
        "允许场景穿过墙壁、家具和地面。选择重置位置即可返回。默认关闭。",
        "Allow whole-scene movement through walls, furniture and floors. Use Reset Position to return. Off by default.",
    ),
    ("Jason 与 Lucia 的互动提示", "Jason & Lucia Prompts"),
    (
        "显示 Jason 与 Lucia 之间的共度时光、家具、墙壁和车辆提示。关闭后仍可使用送回家、快捷键和其他联系人。",
        "Show Spend Time, furniture, wall and car prompts between Jason and Lucia. Turning this off keeps Send Home, manual shortcuts and other contacts available.",
    ),
    ("陌生人（Jason 的手机）", "Strangers (Jason's Phone)"),
    (
        "Jason 搭讪后保存联系人。仅截取游戏窗口中的一张头像，保存在本机。关闭可隐藏应用并停止保存。",
        "Save contacts after Jason flirts. Takes one portrait from the game window only. Stored on this PC. Turn off to hide the app and stop saving.",
    ),
    ("脱衣舞俱乐部工作（Lucia）", "Strip Club Job (Lucia)"),
    (
        "在 Jack of Hearts、Delights Cabaret 或 NINE1NINE 打卡上班。返回舞池后仍在上班，打卡下班即可结束。",
        "Clock in at Jack of Hearts, Delights Cabaret or NINE1NINE. Return to Floor keeps your shift active. Clock Out ends it.",
    ),
    (
        "按住 Xbox 手柄上的 X 或键盘上的 B 接受私人舞蹈中的邀请。在 Jack of Hearts，将剩余现金花到 250 美元或以下。在 Delights 和 NINE1NINE 给四次小费即可免费。仅在本机读取游戏界面的小块区域。",
        "Hold X on Xbox or B on the keyboard to accept a private dance offer. At Jack of Hearts, spend down to $250. At Delights and NINE1NINE, four tips make the offer free. Reads small areas of the game HUD locally.",
    ),
    ("场景未能启动，未扣款。", "Could not start scene. No payment taken."),
    (
        "没有安全的返回位置。请从主舞池重新开始。",
        "No safe return. Start a new dance from the main floor.",
    ),
    ("未能找到两名笼舞表演者。", "Could not find both cage performers."),
    ("Delights 笼舞", "DELIGHTS CAGE"),
    ("免费 VIP 特殊服务", "FREE VIP HAPPY ENDING"),
    (
        "按住 X（Xbox）或 B（键盘）接受。",
        "Hold X (Xbox) or B (keyboard) to accept.",
    ),
    ("下一个表情动作", "Next Emote Move"),
    ("神情：妩媚微笑", "Mood: Flirty Smile"),
    ("今晚最后一首歌永远归我。告诉我你想听什么。", "Last song of the night is always mine. Tell me what you want to hear."),
    ("你可以叫我 Mona。音乐你来挑，下一首歌就由我来定。", "You can call me Mona. If you pick the music, I get to pick the next song."),
    ("我今晚提前下台。想把我从俱乐部带走吗？", "I'm off the floor early tonight. Want to steal me away from the club?"),
    ("除非听到一首值得光脚跳的歌，否则高跟鞋不脱。", "The heels stay on until I hear a song worth dancing barefoot to."),
    ("私人演出之前我还是会心跳加速。别告诉姐妹们。", "I still get butterflies before a private show. Don't tell the girls."),
    ("我接受点单。用西班牙语点的更佳。", "I take requests. Especially if you ask me in Spanish."),
    ("演出后我有一小时空档，还有一份攒了很久的歌单。", "I have an hour free after my set and a playlist I've been saving."),
    ("我喜欢安静的房间、够响的音响，还有清楚自己想要什么的女人。", "I like a quiet room, a loud stereo and a woman who knows what she likes."),
    ("最后一场结束后过来接我。亮片我来带。", "Come get me after the last set. I'll bring the glitter."),
    ("Downtown 很快就玩腻了。我们自己开个小派对吧。", "Downtown gets old fast. Let's have a little party of our own."),
    ("我整天都在打量人。今晚我想有人抓到我在偷看她。", "I spot people all day. Tonight I want someone to catch me looking at her."),
    ("天亮练普拉提，入夜去跳舞。我对歪歪的笑毫无抵抗力。", "Pilates at dawn, dancing after dark. I have a weakness for a crooked smile."),
    ("带我去你最喜欢看城市灯火的地方。零食我来带。", "Show me your favorite place to watch the city lights. I'll bring snacks."),
    ("头发里有盐粒，车里有沙。想玩到日落之后吗？", "Salt in my hair, sand in the car. Want to stay out past sunset?"),
    ("我能带我们混进泳池派对。不过我更想跟你从后门溜走。", "I can get us into the pool party. I'd rather slip out the back with you."),
    ("我整周都泡在水上。带我去有自动点唱机的地方。", "I spend all week on the water. Take me somewhere with a jukebox."),
    ("我完美的约会以冰咖啡开场，以闹钟没响收尾。", "My perfect date starts with iced coffee and ends with a missed alarm."),
    ("我做歌单很有一手。让我拿十分钟音箱线。", "I make a mean playlist. Let me have the aux for ten minutes."),
    ("比谁先跑到街角。输的人请第一轮。", "Race you to the corner. Loser buys the first round."),
    ("我教你这几步，条件是第二支舞你来带我。", "I'll teach you the steps if you promise to lead the second dance."),
    ("我能举起自己两倍体重，却还是会在漂亮女人面前害羞。", "I can lift twice my weight and still get shy around pretty women."),
    ("我下节课取消了。你有空一起搞点小麻烦吗？", "My next class got canceled. You free for a little trouble?"),
    ("我总是站在镜头前。手机就留在车里吧。", "I'm always in front of a camera. Let's leave our phones in the car."),
    ("想找一个练腿日之后愿意跟我分一份薯条的姑娘。", "Looking for a girl who will split fries with me after leg day."),
    ("我教你跳萨尔萨，换一趟沿海兜风。", "I'll trade you a salsa lesson for a ride along the coast."),
    ("我知道一片海滩，在那儿还能看见星星。", "I know a beach where you can still see the stars."),
    ("上班时节奏由我定。今晚目的地你来挑。", "I set the pace at work. Tonight you pick the destination."),
    ("球鞋胜过高跟鞋。二手店胜过商场。深夜胜过早午餐。", "Sneakers over heels. Thrift stores over malls. Late nights over brunch."),
    ("我收集老唱片和烂笑话。把你最差的那个讲给我听。", "I collect old records and terrible jokes. Give me your worst one."),
    ("跟我说说那道疤，我就跟你说说我的纹身。", "Tell me about the scar and I'll tell you about the tattoo."),
    ("我整晚都在替别人安排计划。给我点惊喜吧。", "I spend all night making plans for other people. Surprise me."),
    ("顶层公寓的景色很美。我希望身边的人更美。", "The penthouse view is pretty. I'm hoping the company is prettier."),
    ("刚结束一场泳池拍摄。头发一团乱，感觉好极了。", "Just wrapped a pool shoot. My hair is a mess and I feel fantastic."),
    ("下班了。你要是能找到青柠，我就给我们调点冰的。", "Off the clock. I'll make us something cold if you find the lime."),
    ("在屋顶谁都认识我。我们去没人认得我们的地方吧。", "Everyone knows me up on the roof. Let's go somewhere nobody does."),
    ("我的最后一首曲子正在放。灯亮之前来找我。", "My last track is playing. Come find me before the lights come on."),
    ("我会打六种绳结。比基尼的蝴蝶结还是系不好。", "I can tie six kinds of knots. Still can't tie a decent bikini bow."),
    ("我把最好的凉亭留了两个人。或者我们干脆走人。", "I saved the best cabana for two. Or we could get out of here."),
    ("我是设计泳装的。可我还是会把闺蜜们的衣服全借一遍。", "I design swimwear. Somehow I still borrow all my girlfriends' clothes."),
    ("这城里每个泳池我都知道。有哪个心头好我可能漏了？", "I know every pool in the city. Got a favorite I might have missed?"),
    ("我在船上站得稳，方向感却差得要命。来接我？", "I have sea legs and a terrible sense of direction. Pick me up?"),
    ("城里任何一张桌子我都能订到。今晚我只想两人份外卖。", "I can book any table in town. Tonight I just want takeout for two."),
    ("我最喜欢的时刻从来不会出现在我的动态里。", "My favorite moments never make it onto my feed."),
    ("宾客名单我看够了。今晚我只需要一个名字。", "I'm done with the guest list. Tonight I only need one name."),
    ("整个下午泡录音室，整夜泡俱乐部。想听样带吗？", "Studio all afternoon, club all night. Want to hear the demo?"),
    ("有段新词一直在我脑子里转。给我个理由把它换掉。", "I've got a new verse stuck in my head. Give me a reason to change it."),
    ("我这份工作最棒的地方，是知道该在什么时候离开派对。", "Best part of my job is knowing exactly when to leave the party."),
    ("我可以用军刀开香槟。我们就从汽水开始吧。", "I can open champagne with a sword. Let's start with a soda."),
    ("我知道水边有个小地方，一直开到天亮。", "I know a little place by the water that stays open until dawn."),
    ("今晚不上台。只有我、一双替换的鞋，还有我喜欢的姑娘。", "No stage tonight. Just me, a change of shoes and a girl I like."),
    ("我靠让人回头吃饭。有人让我回头，我也喜欢。", "I make a living turning heads. I like it when someone turns mine."),
    ("我刚下班。告诉我你还没睡。", "My shift just ended. Tell me you're still up."),
    ("我不聊闲话。这周你干过最疯狂的事是什么？", "I don't do small talk. What's the wildest thing you've done this week?"),
    ("车开着我都能帮你补眼线。昨晚刚试过。", "I can fix your eyeliner in a moving car. Tested that one last night."),
    ("门口的人我熟。我们可以不用排队，也可以干脆不进这家俱乐部。", "I know the people at the door. We can skip the line or the whole club."),
    ("我是为音乐来的。留下来是想有机会认识你。", "I came for the music. I'm staying for a chance to meet you."),
    ("脱下演出服，换上我最爱的牛仔裤。我们去哪儿？", "Out of costume and in my favorite jeans. Where are we going?"),
    ("我在聚光灯下跳舞。我最爱的约会在黑暗里。", "I dance under a spotlight. My favorite dates happen in the dark."),
    ("再来一场生日派对，我就要尖叫了。带我开车兜风吧。", "One more birthday party and I'm going to scream. Take me for a drive."),
    ("最后一轮酒是我最爱的时刻。什么都变得坦诚。", "Last call is my favorite time of night. Everything gets honest."),
    ("听起来不错。今晚就预约吧。", "Sounds good. Let's book tonight."),
    ("再次预约", "Book again"),
    ("太好了。我这就去你那儿。", "Perfect. I'm on my way to your place."),
    ("免费邀请", "Invite for Free"),
    ("我很乐意。我们见面吧。", "I'd love to. Let's meet up."),
    ("给我几分钟。在你那儿见！", "Give me a few minutes. See you at yours!"),
    ("想再一起玩吗？", "Want to hang out again?"),
    ("私人预约  |  $180 - $350", "Private bookings  |  $180 - $350"),
    ("结识附近的女性  |  免费", "Meet women nearby  |  Free"),
    ("SIREN  |  舞者", "SIREN  |  DANCERS"),
    ("Siren > 舞者", "Siren > Dancers"),
    ("SIREN  |  约会", "SIREN  |  DATES"),
    ("Siren > 约会", "Siren > Dates"),
    ("SIREN  |  结识女性", "SIREN  |  MEET WOMEN"),
    ("\"哇。再来一次，慢一点。\"", "\"Wow. Try that again, slower.\""),
    ("\"一上来就这么直接？你得再加把劲。\"", "\"Straight to that? You'll have to do better.\""),
    ("\"可爱。不过可没这么容易。\"", "\"Cute. But it's not going to be that easy.\""),
    ("\"嗯。还没被说服。你还有什么招？\"", "\"Hm. Not sold yet. What else you got?\""),
    ("\"就这套词？认真的？行吧，说说看。\"", "\"That line? Really? Okay, talk to me.\""),
    ("她笑了。继续。", "She laughs. Keep going."),
    ("她微微笑了。这话戳中了。", "She smiles. That landed."),
    ("她往你这边靠近了一点。", "She steps a little closer."),
    ("\"呃……好吧。\" 这话没奏效。", "\"Uh... okay.\" That didn't land."),
    ("她看起了手机。你快失去她了。", "She checks her phone. You're losing her."),
    ("她移开了视线。这话说错了。", "She looks away. Wrong move."),
    ("他对你动心了 — 他要跟你一起离开俱乐部！带他回你的住处。", "He's into you — he's leaving the club with you! Take him back to your place."),
    ("干得漂亮！他正跟着你走出俱乐部 — 去你的车旁或住处吧。", "Smooth work! He's following you out of the club — head to your car or crib."),
    ("第一眼你就把他拿下了 — 带他出去，带他回家。", "You had him from the first look — lead him outside and take him home."),
    ("口才到位！他要跟你走了 — 带他回你的住处（或找辆安静的车 / 一堵墙）。", "Smooth rizz! He's coming with you — take him back to your place (or find a quiet car/wall)."),
    ("他是你的人了 — 带他上车，回你的住处。", "He's all yours — lead him to your car and head back to your crib."),
    ("搭讪成功！他现在跟着你了 — GPS 已指向最近的安全屋。", "Clean pickup! He's following you now — GPS set to your nearest safehouse."),
    ("\"今晚不行，甜心。我是跟哥们儿一起来的。\"", "\"Not tonight, sweetheart. I'm here with my boys.\""),
    ("他摇了摇头，转身回到吧台。", "He shakes his head and turns back to the bar."),
    ("\"想得美，宝贝。我可不会跟你离开俱乐部。\"", "\"Nice try, mami. I'm not leaving the club with you.\""),
    ("被拒绝了！他一笑置之，转身回到音乐中。", "Rejected! He laughs it off and goes back to the music."),
    ("\"继续走吧，女士。没兴趣。\"", "\"Keep walking, lady. Not interested.\""),
    ("他嗤了一声，摇摇头，径直从你身边走过。", "He scoffs, shakes his head, and brushes right past you."),
    ("\"认真的？去找别人试试吧。\"", "\"Seriously? Try that on someone else.\""),
    ("被甩了！他挥手赶你，继续沿街走去。", "Curved! He waves you off and keeps moving down the block."),
    ("\"天啊。慢点，我连你名字都不知道。\"", "\"Damn. Slow down, I don't even know your name.\""),
    ("\"一上来就这么直接？先请我喝一杯。\"", "\"Straight to that? Buy me a drink first.\""),
    ("\"行，我在听。不过还没被说服。\"", "\"Okay, I'm listening. Not sold yet.\""),
    ("\"嗯。就这样？你还有什么招？\"", "\"Hm. That's it? What else you got?\""),
    ("\"就这套词？认真的？行吧，说说看。\"", "\"That line? Really? Alright, talk to me.\""),
    ("他咧嘴笑了。这话戳中了。", "He grins. That landed."),
    ("他笑了。继续。", "He laughs. Keep going."),
    ("他往你这边靠近了一点。", "He steps a little closer."),
    ("他看起了手机。你快失去他了。", "He checks his phone. You're losing him."),
    ("他移开了视线。这话说错了。", "He looks away. Wrong move."),
    ("\"我猜，这话你对这儿每个女孩都说过。\"", "\"Let me guess, you say that to every girl out here.\""),
    ("\"只对会当场拆穿我的那些说。\"", "\"Only the ones who'd call me out on it.\""),
    ("\"是啊，而且通常都管用。\"", "\"Yeah, and it usually works.\""),
    ("\"我今天真是累惨了。没心情玩花样。\"", "\"I've had a really long day. I'm not in the mood for games.\""),
    ("\"有道理。想说说吗？\"", "\"Fair. Want to tell me about it?\""),
    ("\"来吧，笑一个。\"", "\"Come on, smile a little.\""),
    ("\"所以你到底是干什么的？\" 她听起来是真好奇。", "\"So what do you even do?\" She sounds actually curious."),
    ("\"打点零工。没什么好吹的。\"", "\"Odd jobs. Nothing I'd brag about.\""),
    ("\"我在这块儿还算个人物。\"", "\"I'm kind of a big deal around here.\""),
    ("\"行，逗我笑。你只有一次机会。\"", "\"Okay, make me laugh. You've got one shot.\""),
    ("\"这句我在镜子前练过。在那儿效果更好。\"", "\"I practiced this in the mirror. It went better there.\""),
    ("\"我可不是会逗人笑的那种人。\"", "\"I'm not really the funny type.\""),
    ("她上下打量你。\"你总这么穿？\"", "She looks you up and down. \"You always dress like that?\""),
    ("\"这已经是我用心打扮了。\"", "\"This is me making an effort.\""),
    ("\"你也好意思说别人。\"", "\"You're one to talk.\""),
    ("\"我朋友还在等我，你知道吗。\"", "\"My friends are waiting for me, you know.\""),
    ("\"那我就快点。一分钟，你来决定。\"", "\"Then I'll be quick. One minute, and you decide.\""),
    ("\"别管他们，让他们等着。\"", "\"Forget them, they can wait.\""),
    ("\"我前任也是这么自信。结果不太好。\"", "\"My ex had that same confidence. Didn't end well.\""),
    ("\"那就慢慢来。没压力。\"", "\"Then let's go slow. No pressure.\""),
    ("\"听起来是他驾驭不了你。\"", "\"Sounds like he couldn't handle you.\""),
    ("\"我刚搬来这儿。这城市我几乎不熟。\"", "\"I just moved here. I barely know the city.\""),
    ("\"你怎么会选 Vice City？\"", "\"What made you pick Vice City?\""),
    ("\"很简单。跟着我就行。\"", "\"It's easy. Just stick with me.\""),
    ("她忍着不笑。\"你是不肯放弃是吧？\"", "She tries not to smile. \"You don't give up, do you?\""),
    ("\"你一句话我就走。可你在笑。\"", "\"Say the word and I'm gone. But you're smiling.\""),
    ("\"绝不。我想要的东西总能拿到。\"", "\"Never. I always get what I want.\""),
    ("\"我喜欢敢疯的人。你看着有点太乖了。\"", "\"I like people who do crazy stuff. You look kind of safe.\""),
    ("\"给我一天，我就把这印象毁掉。\"", "\"Give me a day and I'll ruin that opinion.\""),
    ("\"乖点挺好。我十点就上床睡了。\"", "\"Safe is good. I'm in bed by ten.\""),
    ("\"我最讨厌男人只顾着说他自己。\"", "\"I hate when guys only talk about themselves.\""),
    ("\"那换你。你喜欢什么？\"", "\"Then your turn. What are you into?\""),
    ("\"我也一样。比如说有一次，我……\"", "\"Same. Like this one time, I...\""),
    ("\"你好像很紧张。\" 她说得很温和。", "\"You seem nervous.\" She says it kindly."),
    ("\"有一点。你有点让人压力大。\"", "\"A little. You're kind of intimidating.\""),
    ("\"我？紧张？得了吧。\"", "\"Me? Nervous? Please.\""),
    ("\"你这样的女人不会主动找上我这种男人。有什么猫腻？\"", "\"Women like you don't just walk up to guys like me. What's the catch?\""),
    ("\"没猫腻。我喜欢我看到的。\"", "\"No catch. I liked what I saw.\""),
    ("\"也许我需要个司机。开玩笑的。基本是。\"", "\"Maybe I need a driver. Kidding. Mostly.\""),
    ("\"班太长。我站得腿都废了。\"", "\"Long shift. I'm dead on my feet.\""),
    ("\"那就陪我坐一会儿。说说看。\"", "\"Then sit with me a minute. Tell me about it.\""),
    ("\"醒醒，papi。我就在这儿。\"", "\"Wake up, papi. I'm right here.\""),
    ("\"那你是干什么的？\" 他听起来是真好奇。", "\"So what do you do?\" He sounds actually curious."),
    ("\"杂七杂八什么都干。没什么能写进简历的。\"", "\"A little of this, a little of that. Nothing I'd put on a resume.\""),
    ("\"远比你应付得来的多。\"", "\"Way more than you could handle.\""),
    ("\"那就来吧。让我开开眼。\"", "\"Go on then. Impress me.\""),
    ("\"我不模仿，我来真的。\"", "\"I don't do impressions. I do the real thing.\""),
    ("\"我根本用不着。看看我就知道了。\"", "\"I shouldn't have to. Look at me.\""),
    ("他上下打量你。\"你总这么直接？\"", "He looks you up and down. \"You always this direct?\""),
    ("\"只在值得的时候。\"", "\"Only when it's worth it.\""),
    ("\"只对看着很饥渴的男人。\"", "\"Only with guys who look desperate.\""),
    ("\"我哥们儿还在等我，你知道吗。\"", "\"My boys are waiting on me, you know.\""),
    ("\"那我就快点。一杯酒，你来决定。\"", "\"Then I'll be quick. One drink, and you decide.\""),
    ("\"甩了他们。他们死不了。\"", "\"Ditch them. They'll live.\""),
    ("\"上一个这么跟我说话的女孩把我的车偷走了。\"", "\"Last girl who talked to me like this stole my car.\""),
    ("\"钥匙你自己留着。我有自己的车。\"", "\"Keep your keys. I've got my own ride.\""),
    ("\"听起来是你活该。\"", "\"Sounds like you deserved it.\""),
    ("\"我不是本地人。这城市太闹了。\"", "\"I'm not from around here. This city's a lot.\""),
    ("\"你从哪儿来？怎么会来这儿？\"", "\"Where are you from? What brought you down here?\""),
    ("\"跟着我就没事。\"", "\"Stick with me and you'll be fine.\""),
    ("他藏不住笑。\"你不肯放过这事儿是吧？\"", "He can't hide the grin. \"You're not gonna let this go, huh?\""),
    ("\"你让我走我就走。可你在笑。\"", "\"Tell me to walk and I'm gone. But you're smiling.\""),
    ("\"不。我想要的东西总能拿到。\"", "\"Nope. I always get what I want.\""),
    ("\"我喜欢身上带点危险味道的女孩。你看着挺乖。\"", "\"I like a girl with a little danger in her. You seem sweet.\""),
    ("\"乖？给我一晚，我把这印象改掉。\"", "\"Sweet? Give me one night to fix that.\""),
    ("\"乖点挺好。我十点就上床睡了。\"", "\"Sweet's good. I'm in bed by ten.\""),
    ("\"这里大多数女孩只想找个人替她们买单。\"", "\"Most girls in here just want someone to pay their tab.\""),
    ("\"那第一轮我请。\"", "\"First round's on me, then.\""),
    ("\"聪明的女孩。你喝什么？\"", "\"Smart girls. What are you drinking?\""),
    ("\"你好像很紧张。\" 他说得很温和。", "\"You seem nervous.\" He says it kindly."),
    ("好感 1 / 4", "INTEREST 1 / 4"),
    ("好感 2 / 4", "INTEREST 2 / 4"),
    ("好感 3 / 4", "INTEREST 3 / 4"),
    ("耶！我这就去你那儿 ;)", "Yay! Heading right over to your place now ;)"),
    ("我这就直奔你家 ;)", "Heading straight over to your crib now ;)"),
    ("噢说定了 ;) 我这就去你那儿！", "Ooh bet ;) On my way to your place right now!"),
    ("来 Ocean Beach 的 Venus Fitness 外面接我！", "Come pick me up outside Venus Fitness in Ocean Beach!"),
    ("我这就去你那儿 ;)", "Heading straight over to your place now ;)"),
    ("不用多说了宝贝 ;) 我这就去你家！", "Say less babe ;) Heading over to your crib right now!"),
    ("当然好啊 ;) 我这就去你那儿！", "Hell yeah ;) Heading straight to your place right now!"),
    ("NINE1NINE 夜店", "NINE1NINE Nightclub"),
    ("The Vault 夜店", "The Vault Nightclub"),
    ("来 Crosstown 的 Jack of Hearts 外面接我！", "Come scoop me outside Jack of Hearts in Crosstown!"),
    ("太好了 ;) 我这就去你家！", "Awesome ;) Heading straight over to your crib now!"),
    ("Vice Beach 的 Ajax Gym", "Ajax Gym on Vice Beach"),
    ("宝贝，我这就去你那儿 ;)", "On my way to your place right now babe ;)"),
    ("我这就直奔你那儿 ;)", "Heading straight to your place now ;)"),
    ("我这就直接去你那儿了 ;)", "Headed straight over to your place now ;)"),
    ("Rico Huxley Hotel", "the Rico Huxley Hotel"),
    ("在俱乐部认识", "Met at a club"),
    ("在街头认识", "Met on the street"),
    ("按两次 Y 或 Delete 可移除。", "Press Y or Delete twice to remove."),
    ("你们初次见面的地方", "the spot where you met"),
    ("嗨，你！还以为你永远不会给我发消息呢。你在忙什么？", "Hey you! Wasn't sure you'd ever text me. What are you up to?"),
    ("有啊，我有空。把地址发给我，我这就过去！", "Yeah, I'm free. Send me the address, I'm on my way!"),
    ("当然！来我发给你的那个地方接我。", "Sure! Pick me up at the spot I sent you."),
    ("当然！我还在我们见面的地方，来接我吧。", "Sure! I'm right where we met, come pick me up."),
    ("还没有人", "Nobody yet"),
    ("你搭讪到的陌生人会出现在这里", "Strangers you pick up show up here"),
    ("在街头或俱乐部里跟人调情。如果她答应了，她就会被保存在这里。", "Flirt with someone on the street or in a club. If she says yes, she gets saved here."),
    ("无法读取联系人。你的原始文件没有被改动。", "Could not read contacts. Your original file was left alone."),
    ("你的列表已满。移除一个联系人并重启来腾出空间。", "Your list is full. Remove a contact and restart to free space."),
    ("重启游戏即可复用已移除联系人的照片栏位。", "Restart the game to reuse removed contacts' photo slots."),
    ("无法清除旧照片。请检查 Strangers 文件夹。", "Could not clear an old photo. Check the Strangers folder."),
    ("无法读取这套服装。", "Could not read this outfit."),
    ("无法保存这个联系人。请检查 Strangers 文件夹。", "Could not save this contact. Check the Strangers folder."),
    ("无法清除头像。联系人已保留。", "Could not clear the portrait. Contact kept."),
    ("照片已清除，但联系人无法移除。", "Picture cleared but the contact could not be removed."),
    ("柔和（只有呻吟）", "Soft (moans only)"),
    ("普通（尖叫声逐渐增强）", "Normal (screams build up)"),
    ("狂野（频繁尖叫）", "Wild (frequent screams)"),
    ("VIP 到店", "VIP Incall"),
    ("共度时光（双人 / 三人）", "Spend Time (Pair / Trio)"),
    ("仅手动（C / LB+A）", "Manual Only (C / LB+A)"),
    ("自动（30 秒）", "Auto (30s)"),
    ("自动（60 秒）", "Auto (60s)"),
    ("高潮（口交 / 颜射）", "Climax (Oral / Facial)"),
    ("高潮（内射）", "Climax (Internal)"),
    ("正在约会", "ON A DATE"),
    ("约会期间不能找客人。", "You can't look for clients while you're on a date."),
    ("下一个舞蹈风格", "Next Dance Style"),
    ("Crosstown 公寓", "Crosstown Apartment"),
    ("没问题！回你的公寓去，我就在外面等你。", "Bet! Head to your apartment and I'll meet you right outside."),
    ("找不到能让整个小组站稳的连续地面。", "Could not find a continuous floor under the group."),
    ("小组会跨过台阶或边缘。", "The group would cross a step or ledge."),
    ("有墙壁、天花板或物体挡着。", "A wall, ceiling or object is in the way."),
    ("有车辆挡着。", "A vehicle is in the way."),
    ("VISF - 缺少动画包", "VISF - MISSING PACK"),
    ("把两位客人都叫近一点，再试一次。", "Bring both guests closer and try again."),
    ("无法用所选客人开始。", "Could not start with the selected guests."),
    ("完全裸体", "Completely Nude"),
    ("高潮效果已关闭（在“模组设置 > 亲密”中开启）", "Climax effects are OFF (enable in Mod Settings > Intimacy)"),
    ("射精与高潮效果", "Ejaculate & Climax Effects"),
    ("开启原版射精喷射、颜射与胯部事后滴落、节奏性的阴茎脉动、高潮表情与顶点呻吟（场景中用 C / LB+RS 触发）。", "Enable native ejaculation spurts, facial/pelvic aftermath drips, rhythmic shaft pulses, climax expressions, and peak moans (trigger mid-scene with C / LB+RS)."),
    ("射精强度", "Ejaculate Intensity"),
    ("控制高潮喷射量与收缩脉动次数（微弱 = 4 次，标准 = 5 次，强力 = 6 次）。", "Control climax burst volume & contraction pulse count (Subtle = 4 pulses, Standard = 5 pulses, Heavy = 6 pulses)."),
    ("自动高潮计时", "Auto-Climax Timer"),
    ("可随时手动触发高潮（C / LB+RS），也可在场景进行中每 30 秒 / 60 秒自动触发。", "Trigger climax manually anytime (C / LB+RS) or also fire automatically every 30s / 60s during active scenes."),
    ("高潮后结束场景", "End Scene After Climax"),
    ("关闭时（默认），射完后会平滑回到动画循环，让你继续或切换阶段。开启后会在高潮结束后自动结束场景。", "When OFF (default), returns smoothly to the animation loop after cumming so you can keep going or switch stages. Turn ON to end the scene automatically after climax."),
    ("叫声强度", "Vocal Intensity"),
    ("柔和保留原版声音。普通会在场景升温时偶尔加入尖叫与低吼。狂野会来得更早、更频繁。", "Soft keeps the original voices. Normal adds occasional screams and grunts as scenes heat up. Wild adds them early and more often."),
    ("调情被拒概率（Lucia）", "Flirt Rejection Chance (Lucia)"),
    ("调整俱乐部与街上的男人拒绝 Lucia 调情的频率。", "Adjust how often club & street men reject Lucia's flirting."),
    ("轻按可循环切换预设或重置自定义服装；长按可对每个角色单独控制各件衣物。", "Tap to cycle presets or reset custom clothes. Hold for individual clothing controls for each actor."),
    ("手柄：高潮 / 射精", "Pad: Climax / Ejaculate"),
    ("用于在场景中途触发射精与高潮效果的手柄组合键（默认 LB+RS，交换后为 RB+RS）。", "Controller combo to trigger ejaculation & climax effects mid-scene (default LB+RS, or RB+RS when swapped)."),
    ("键鼠：高潮 / 射精", "KB+M: Climax / Ejaculate"),
    ("用于在场景中途触发射精与高潮效果的键鼠按键、组合键或鼠标按键（默认 C）。", "KB+M key, combo, or mouse button to trigger ejaculation & climax effects mid-scene (default C)."),
    ("受邀客人", "INVITED GUESTS"),
    ("Mandy 凑近了你。你想怎么和她共度时光？", "Mandy leans in close. How do you want to spend time with her?"),
    ("她凑近了你。你想怎么和她共度时光？", "She leans in close. How do you want to spend time with her?"),
    ("车内服务", "Car Session"),
    ("稳妥出击 — 请她喝一杯", "Play It Smooth — Offer Her a Drink"),
    ("大胆一点 — 邀她回你家", "Be Bold — Invite Her Back to Yours"),
    ("他隔着俱乐部的舞池与你对上眼。你打算怎么出招？", "He catches your eye across the club floor. How do you make your move?"),
    ("顺滑台词 — 让他请你喝一杯并约他出去", "Smooth Line — Let Him Buy You a Drink & Invite Him Out"),
    ("大胆出招 — 让他直接跟你回家", "Bold Move — Ask Him to Come Straight Home With You"),
    ("你在街上与他对上眼。放手一搏吧：", "You catch his eye on the street. Shoot your shot:"),
    ("顺滑夸赞 — 稍微调情并邀他同行", "Smooth Compliment — Flirt a Little & Invite Him"),
    ("大胆出招 — 直接邀他回你家", "Bold Move — Invite Him Straight Back to Yours"),
    ("左/右：角色   上/下：部位   Enter：切换   Backspace：关闭", "Left/Right: Actor   Up/Down: Item   Enter: Toggle   Backspace: Close"),
    ("十字键 左/右：角色   上/下：部位   A：切换   B：关闭", "D-pad L/R: Actor   U/D: Item   A: Toggle   B: Close"),
    ("来 Crosstown 的 Jack of Hearts 外面接我。", "Come scoop me outside Jack of Hearts Crosstown."),
    ("嗨，很高兴认识你！要不要再约一次？", "Hey, good meeting you! Want to hang out again?"),
    ("接受免费特殊服务", "Accept FREE Happy Ending"),
    ("她动心了", "SHE'S IMPRESSED"),
    ("她动心了 —— 跳完这支舞，就有特别优惠。", "She's impressed - finish the dance for a special offer."),
    ("VIP 特殊服务", "VIP HAPPY ENDING"),
    ("她主动提出", "SHE'S OFFERING"),
    ("这些打赏之后，她愿意免费给你一次 VIP 特殊服务！", "She's offering you a FREE VIP Happy Ending after those tips!"),
    ("自然阴毛", "Natural Bush"),
    ("浓密阴毛", "Full Thick Bush"),
    ("自然多毛", "Natural Hairy"),
    ("暗棕", "Dark Brown"),
    ("髋部肌肉", "Hip Muscle"),
    ("前臂肌肉", "Forearm Muscle"),
    ("颈部 / 斜方肌", "Neck / Traps Muscle"),
    ("NPC：Raina（大码 XXL 版型）", "NPC: Raina (Plus-Size XXL-Fit)"),
    ("VI 身材工作室（fr1 大码版型）", "VI Body Studio (fr1 Plus-Size Fit)"),
    ("受 Raina（cs_raina_koleva）启发的加大码 XXL 女性比例，基于 Lucia 的 fr1 骨架并使用重型法线贴图，确保 100% 常规衣柜服装都能干净贴合。", "Plus-size XXL female proportions inspired by Raina (cs_raina_koleva) built on Lucia's fr1 rig with Heavy normal maps so 100% of regular Wardrobe clothes refit cleanly."),
    ("NPC：极端重型（大码）", "NPC: Heavy Extreme (Plus-Size)"),
    ("Rockstar 原版游戏（PED_BODYSHAPE_HEAVY_EXTREME）", "Rockstar the Xbox title (PED_BODYSHAPE_HEAVY_EXTREME)"),
    ("PED_BODYSHAPE_HEAVY_EXTREME 的原样零售体型：全部 12 个重量通道均为 1.0 + 重型法线贴图，基于 Jason 的 mr1 骨架 —— 适配 100% 常规衣柜服装。", "Exact retail PED_BODYSHAPE_HEAVY_EXTREME build (1.0 across all 12 weight channels + Heavy normal maps) on Jason's mr1 rig — fits 100% of regular Wardrobe clothes."),
    ("NPC：Nate（重型 XXL 版型）", "NPC: Nate (Heavy XXL-Fit)"),
    ("VI 身材工作室（mr1 Nate XXL 版型）", "VI Body Studio (mr1 Nate XXL-Fit)"),
    ("受 Nate Bozer（cs_nate_bozer）启发的柔软宽大 XXL 比例，基于 Jason 的 mr1 骨架并使用重型法线贴图，确保 100% 常规衣柜服装都能干净贴合。", "Soft, broad XXL proportions inspired by Nate Bozer (cs_nate_bozer) built on Jason's mr1 rig with Heavy normal maps so 100% of regular Wardrobe clothes refit cleanly."),
    ("NPC：Francisco（壮硕大码版型）", "NPC: Francisco (Big Stocky-Fit)"),
    ("VI 身材工作室（mr1 Francisco 大版型）", "VI Body Studio (mr1 Francisco Big-Fit)"),
    ("受 Francisco Delgado（cs_francisco_delgado）启发的厚实宽肩壮硕重型体格，基于 Jason 的 mr1 骨架并使用重型法线贴图，确保 100% 常规衣柜服装都能干净贴合。", "Thick, wide-shouldered stocky heavy build inspired by Francisco Delgado (cs_francisco_delgado) built on Jason's mr1 rig with Heavy normal maps so 100% of regular Wardrobe clothes refit cleanly."),
    ("角色发型", "Character Hair"),
    ("角色体型", "Character Body"),
    ("原版（默认）", "Stock (Default)"),
    ("加载中...", "Loading..."),
    ("自定义 / 沙龙", "Custom / Salon"),
    ("（不兼容）", " (Incompatible)"),
    ("发色", "Hair Color"),
    ("面部妆容", "Face Makeup"),
    ("眉毛颜色", "Eyebrow Color"),
    ("胡须", "Facial Hair"),
    ("全身体毛", "Full Body Hair"),
    ("在「Jason 身材预设」开启时应用。原版身材会保留他在游戏中的肌肉水平。", "Applied when Jason Body Presets is on. Vanilla Stock keeps his in-game muscle level."),
    ("允许此预设使用极端滑块范围。", "Allow extreme slider ranges for this preset."),
    ("腰侧赘肉 / 腰间赘肉", "Love Handles / Muffin"),
    ("准备中...", "Preparing..."),
    ("恢复中...", "Restoring..."),
    ("重试恢复", "Retry restore"),
    ("没有可恢复的完整服装", "no complete outfit available to restore"),
    ("所有带编号的名称都已被占用，请换一个预设名称。", "All numbered names are taken. Choose a different preset name."),
    ("该目标没有持久化的模型密钥", "No persistent model key for this target"),
    ("角色替换", "Character Swap"),
    ("面部、皮肤与眼睛", "Face, Skin & Eyes"),
    ("头发、眉毛与睫毛", "Hair, Brows & Lashes"),
    ("妆容、唇部与指甲", "Makeup, Lips & Nails"),
    ("穿孔与牙套", "Piercings & Grills"),
    ("体形与形变", "Body Shape & Morphs"),
    ("皮肤细节与体毛", "Skin Details & Body Hair"),
    ("胸部间距", "Breast Space"),
    ("自定义姿势", "Custom Pose"),
    ("启动时启用 BBCVIHook", "Enable BBCVIHook on launch"),
    ("在下一次游戏启动时加载第三方脚本。请只使用受信任的模组。", "Load third-party scripts on the next game start. Only use trusted mods."),
    ("标准", "Standard"),
    ("强力", "Heavy"),
];

static EXTRA_TEMPLATES: &[(&str, &str)] = &[
    ("按住接受特殊服务（+${}）", "Hold for Happy Ending (+${})"),
    (
        "为 {} 在游戏内创建的自定义身材预设。",
        "Custom body preset created in-game for {}.",
    ),
    (
        "在游戏内通过 VI OBody 为 {target_label} 保存的自定义身材预设。",
        "Custom body preset saved in-game via VI OBody for {target_label}.",
    ),
    ("未找到预设 {old_slug:?}", "preset {old_slug:?} not found"),
    ("{}：{}（{}/{}）", "{}: {} ({}/{})"),
    ("Jason 睾丸：{} {:.0}%", "Jason Balls: {} {:.0}%"),
    ("Jason 粗度：{} {:.0}%", "Jason Girth: {} {:.0}%"),
    ("Jason 长度：{} {:.0}%", "Jason Length: {} {:.0}%"),
    ("Jason 龟头：{} {:.0}%", "Jason Glans: {} {:.0}%"),
    ("{zh_prefix}：加载中...", "{prefix}: Loading..."),
    ("上唇：{} {:+.0}%", "Upper Lip: {} {:+.0}%"),
    ("下唇：{} {:+.0}%", "Lower Lip: {} {:+.0}%"),
    ("保存身材预设：{}", "Save Body Preset: {target}"),
    ("保存面部预设：{}", "Save Face Preset: {target}"),
    ("删除自定义预设：{}", "Delete Custom Preset: {}"),
    ("删除面部预设：{}", "Delete Face Preset: {fname}"),
    ("唇宽：{} {:+.0}%", "Lip Width: {} {:+.0}%"),
    ("唇部饱满度：{} {:+.0}%", "Lip Fullness: {} {:+.0}%"),
    ("嘴角：{} {:+.0}%", "Lip Corners: {} {:+.0}%"),
    ("大腿骨骼：{} {:.0}%", "Thigh Bone: {} {:.0}%"),
    ("将 {} 重置为原版", "Reset {} to Stock"),
    ("小腿骨骼：{} {:.0}%", "Calf Bone: {} {:.0}%"),
    ("已保存面部预设：{}！", "SAVED FACE: {}!"),
    ("已保存：{}！", "SAVED: {}!"),
    ("已创建面部预设：{}！", "CREATED FACE: {}!"),
    ("已创建：{}！", "CREATED: {}!"),
    ("晒痕：{} {:.0}%", "Tanlines: {} {:.0}%"),
    ("橘皮组织：{} {:.0}%", "Cellulite: {} {:.0}%"),
    ("生长纹：{} {:.0}%", "Stretchmarks: {} {:.0}%"),
    ("确认删除 {}？（按 A）", "Confirm Delete {}? (Press A)"),
    (
        "确认删除面部预设 {}？（按 A）",
        "Confirm Delete Face {fname}? (Press A)",
    ),
    ("胸部骨骼：{} {:.0}%", "Breast Bone: {} {:.0}%"),
    ("腰部骨骼：{} {:.0}%", "Waist Bone: {} {:.0}%"),
    ("臀部骨骼：{} {:.0}%", "Butt Bone: {} {:.0}%"),
    ("解除滑块上限：{}", "Uncapped Limits: {}"),
    ("身体汗液：{} {:.0}%", "Body Sweat: {} {:.0}%"),
    ("身体油光：{} {:.0}%", "Body Oil: {} {:.0}%"),
    ("身材预设：{} [已保存]", "Body Preset: {} [SAVED]"),
    ("重命名身材预设：{}", "Rename Body Preset: {}"),
    ("重命名面部预设：{}", "Rename Face Preset: {fname}"),
    ("面绘不透明度：{} {:.0}%", "Facepaint Opacity: {} {:.0}%"),
    ("面部预设：{fname} [已保存]", "Face Preset: {fname} [SAVED]"),
    ("嗨 Lucia，我是 {who}。今晚有空。我的价码是 ${fee}。要给你留个位子吗？", "Hi Lucia, it's {who}. I'm free tonight. My rate is ${fee}. Shall I save you a spot?"),
    ("预约 {who}（${fee}）", "Book {who} for ${fee}"),
    ("嘿 Lucia，我是 Siren 的 {who}。今晚想见面吗？", "Hey Lucia, it's {who} from Siren. Want to meet up tonight?"),
    ("邀请 {who}", "Invite {who}"),
    ("来 {place} 接我。一会儿见！", "Pick me up at {place}. See you soon!"),
    ("邀请 {}（免费）", "Invite {} (Free)"),
    ("再按一次即可移除 {}。", "Press it again to remove {}."),
    ("与 {name} 见面？", "Meet up with {name}?"),
    ("在 {area} 附近认识，{}。按两次 Y 或 Delete 可移除。", "Met near {area} on {}. Press Y or Delete twice to remove."),
    ("{name} 已添加到你的手机。", "{name} was added to your phone."),
    ("{} 已移除。", "{} was removed."),
    ("{} — {}（+${rate} VIP{}）", "{} — {} (+${rate} VIP{})"),
    ("只和 {first} 共度时光，还是邀请 {second} 一起加入？", "Spend time with {first} alone or invite {second} to join?"),
    ("{display_name} 凑近了你。你想怎么和{pronoun}共度时光？", "{display_name} leans in close. How do you want to spend time with {pronoun}?"),
    ("{session}（保留衣着）- ${keep_outfit_usd}", "{session} (Keep Outfit) - ${keep_outfit_usd}"),
    ("{session}（裸体）- ${naked_usd}", "{session} (Naked) - ${naked_usd}"),
    ("你需要 ${price} 现金才能享受特殊服务。", "You need ${price} cash for a Happy Ending."),
    ("她愿意给你一次 VIP 特殊服务（+${price}）。", "She's offering you a VIP Happy Ending (+${price})."),
    ("原版（{}）", "Stock ({})"),
    ("无法为 {} 保存预设。", "Could not save preset for {}."),
    ("{error}。回滚未完成：{}", "{error}. Rollback incomplete: {}"),
    ("身材预设：{} [模组设置中已关闭]", "Body Preset: {} [OFF in Mod Settings]"),
    ("脱下{}", "Remove {}"),
];

struct Template {
    source: Vec<&'static str>,
    target: Vec<&'static str>,
}

fn split_template(t: &'static str) -> Vec<&'static str> {
    let mut parts = Vec::new();
    let mut start = 0usize;
    let b = t.as_bytes();
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'{'
            && let Some(rel) = t[i..].find('}')
        {
            parts.push(&t[start..i]);
            i += rel + 1;
            start = i;
            continue;
        }
        i += 1;
    }
    parts.push(&t[start..]);
    parts
}

fn templates() -> &'static Vec<Template> {
    static T: OnceLock<Vec<Template>> = OnceLock::new();
    T.get_or_init(|| {
        ZH_EN_TEMPLATES
            .iter()
            .chain(EXTRA_TEMPLATES.iter())
            .map(|(z, e)| Template {
                source: split_template(e),
                target: split_template(z),
            })
            .collect()
    })
}

fn template_zh(input: &str) -> Option<String> {
    // Best match: among all matching templates take the one with the longest literal text
    let mut best: Option<(usize, String)> = None;
    for t in templates() {
        let source = &t.source;
        let target = &t.target;
        if source.len() != target.len() || source.len() < 2 {
            continue;
        }
        let mut rest = input;
        if !rest.starts_with(source[0]) || !rest.ends_with(source[source.len() - 1]) {
            continue;
        }
        let mut captures: Vec<&str> = Vec::with_capacity(source.len() - 1);
        rest = &rest[source[0].len()..];
        let mut ok = true;
        for idx in 1..source.len() {
            let part = source[idx];
            if idx == source.len() - 1 {
                if !rest.ends_with(part) {
                    ok = false;
                    break;
                }
                captures.push(&rest[..rest.len() - part.len()]);
            } else if part.is_empty() {
                captures.push("");
            } else if let Some(pos) = rest.find(part) {
                captures.push(&rest[..pos]);
                rest = &rest[pos + part.len()..];
            } else {
                ok = false;
                break;
            }
        }
        if !ok {
            continue;
        }
        let literal_len: usize = source.iter().map(|p| p.len()).sum();
        if best.as_ref().is_some_and(|(len, _)| *len >= literal_len) {
            continue;
        }
        let mut out = String::new();
        out.push_str(target[0]);
        for (i, cap) in captures.iter().enumerate() {
            out.push_str(cap);
            if i + 1 < target.len() {
                out.push_str(target[i + 1]);
            }
        }
        best = Some((literal_len, out));
    }
    best.map(|(_, s)| s)
}

fn translate(s: &str) -> Cow<'_, str> {
    if let Some(&zh) = exact_map().get(s) {
        Cow::Borrowed(zh)
    } else if let Some(zh) = template_zh(s) {
        Cow::Owned(zh)
    } else {
        Cow::Borrowed(s)
    }
}

pub fn tr(s: &str) -> Cow<'_, str> {
    if is_zh() { translate(s) } else { Cow::Borrowed(s) }
}

/// Only dictionary entries can occupy permanent storage. Dynamic labels and
/// formatted messages are copied by their caller, never interned here.
fn static_map() -> &'static HashMap<&'static str, CString> {
    static MAP: OnceLock<HashMap<&'static str, CString>> = OnceLock::new();
    MAP.get_or_init(|| {
        exact_map()
            .iter()
            .filter_map(|(&en, &zh)| CString::new(zh).ok().map(|cs| (en, cs)))
            .collect()
    })
}

pub fn static_label(s: &'static CStr) -> &'static CStr {
    if is_zh()
        && let Ok(key) = s.to_str()
        && let Some(value) = static_map().get(key)
    {
        return value.as_c_str();
    }
    s
}

pub fn register_choice() {
    crate::switches::register_choice(crate::switches::Choice {
        group: "Language",
        key: "bbc.language",
        label: "Interface Language",
        help: "Choose the interface language. Default keeps the radio in the game language.",
        values: || {
            vec![
                "Default (English, radio follows game)".into(),
                "简体中文".into(),
                "English".into(),
            ]
        },
        get: || mode() as usize,
        set: save,
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn language_overrides_are_explicit() {
        assert_eq!(parse_mode(""), AUTO);
        assert_eq!(parse_mode("unknown"), AUTO);
        assert_eq!(parse_mode("en\r\n"), EN);
        assert_eq!(parse_mode("ZH\n"), ZH);
    }

    #[test]
    fn dynamic_text_does_not_grow_static_storage() {
        let count = static_map().len();
        assert_eq!(translate("Interface Language"), "界面语言");
        assert_eq!(translate("Hold for Happy Ending (+$150)"), "按住接受特殊服务（+$150）");
        for i in 0..2048 {
            let title = format!("Test artist 🎶 {i}");
            assert_eq!(translate(&title), title);
        }
        assert_eq!(static_map().len(), count);
        assert!(count <= ZH_EN.len() + EXTRA_EXACT.len());
    }
}
