"use strict";

/**
 * 阿罗娜（Arona）与普拉娜（Plana）角色配置、Spine 骨骼元数据、全场景原声台词池与三语彩蛋库
 *
 * 所有音频路径均严格对应本仓库 assets/spine/<char>/audio/ 下的真实 .ogg 文件（索引自 voices.md / voices.json）。
 * 每条台词与状态均绑定精细表情编号（对应 Spine 骨骼动画编号与 assets/expressions/ 内置 35+22 张差分图）：
 * - 配音语言为 zh 但条目仅有日服音频时（zhFile 为 null），自动平滑回退播放 jpFile；
 * - 普拉娜多开 Harness 专属绑定 voices.md L76-79（065 三开、067 双开、066/068 多开协作），
 *   并融入 L97-126 程序员趣味改编台词。
 */

const CHARACTER_SPECS = {
  arona: {
    id: "arona",
    displayName: "阿罗娜",
    englishName: "A.R.O.N.A",
    themeVariant: "day",
    skelUrl: "/assets/spine/arona/arona_spr.skel",
    atlasUrl: "/assets/spine/arona/arona_spr.atlas",
    idleAnimationName: "Idle_01",
    eyeCloseAnimationName: "Eye_Close_01",
    rightEyeBone: "R_Eye_01",
    leftEyeBone: "L_Eye_01",
    frontHeadBone: "Head_01",
    backHeadBone: "Head_Back",
    eyeRotationAngle: 76.307,
    stateAnimations: {
      idle: null,
      thinking: "02",
      warning: "04",
      error: "30",
      offline: "99",
      success: "25",
      petting: "03",
      pressed: "18",
      dragged: "28",
      multi_harness: "21",
      theme_conflict: "27",
    },
    scenes: {
      startup: [
        {
          id: "arona_jp_lobby_027",
          jpFile: "jp/lobby/Arona_Work_In_1.ogg",
          zhFile: "zh/lobby/arona_work_in_1.ogg",
          animation: "09",
          text: {
            jp: "お待ちしておりました！",
            zh: "我已经等候多时啦！",
            en: "I've been waiting for you!",
          },
        },
        {
          id: "arona_jp_lobby_028",
          jpFile: "jp/lobby/Arona_Work_In_2.ogg",
          zhFile: "zh/lobby/arona_work_in_2.ogg",
          animation: "31",
          text: {
            jp: "さぁ、お仕事を始める時間です！",
            zh: "来吧，到开始工作的时间啦！",
            en: "Now then, it's time to get to work!",
          },
        },
        {
          id: "arona_jp_lobby_029",
          jpFile: "jp/lobby/Arona_Work_In_3.ogg",
          zhFile: "zh/lobby/arona_work_in_3.ogg",
          animation: "01",
          text: {
            jp: "どのお仕事から始めますか、先生？",
            zh: "老师，要从哪项工作开始呢？",
            en: "Which task shall we start with, Sensei?",
          },
        },
        {
          id: "arona_jp_lobby_032",
          jpFile: "jp/lobby/Arona_Work_In_4.ogg",
          zhFile: "zh/lobby/arona_work_in_4.ogg",
          animation: "22",
          text: {
            jp: "私が先生のお仕事を手伝います！",
            zh: "我来帮老师处理工作！",
            en: "I'll help you with your work, Sensei!",
          },
        },
      ],
      click: [
        {
          id: "arona_jp_lobby_018",
          jpFile: "jp/lobby/Arona_Work_Talk_7_1.ogg",
          zhFile: "zh/lobby/arona_work_talk_7_1.ogg",
          animation: "25",
          text: {
            jp: "さあ、頑張りましょう！先生！",
            zh: "好啦，一起加油吧！老师！",
            en: "Come on, let's do our best, Sensei!",
          },
        },
        {
          id: "arona_jp_lobby_013",
          jpFile: "jp/lobby/Arona_Work_Talk_2.ogg",
          zhFile: "zh/lobby/arona_work_talk_2.ogg",
          animation: "09",
          text: {
            jp: "ご希望のお仕事を選んでください。私が隣で手伝います！",
            zh: "请选择您想处理的工作。我会在一旁协助您的！",
            en: "Please select the task you'd like to do. I'll help right beside you!",
          },
        },
        {
          id: "arona_jp_lobby_015",
          jpFile: "jp/lobby/Arona_Work_Talk_4.ogg",
          zhFile: "zh/lobby/arona_work_talk_4.ogg",
          animation: "31",
          text: {
            jp: "解決するべきことがいっぱいですね！頑張りましょう！",
            zh: "要解决的事情满满当当呢！一起加油吧！",
            en: "There's a whole lot to take care of! Let's do our best!",
          },
        },
        {
          id: "arona_jp_lobby_043",
          jpFile: "jp/lobby/Arona_Work_Sit_Talk_3.ogg",
          zhFile: "zh/lobby/arona_work_sit_talk_3.ogg",
          animation: "11",
          text: {
            jp: "今日はまたっ、どんなことがっ♬ 待ってるのかな〜♪",
            zh: "今天又会♬ 有什么事情在等着我们呢～♪",
            en: "I wonder what's♬ waiting for us today~♪",
          },
        },
        {
          id: "arona_jp_lobby_006",
          jpFile: "jp/lobby/Arona_Academy_Talk_4.ogg",
          zhFile: "zh/lobby/arona_academy_talk_4.ogg",
          animation: "22",
          text: {
            jp: "頑張ってください！",
            zh: "请加油哦！",
            en: "Do your best!",
          },
        },
        {
          id: "arona_jp_lobby_022",
          jpFile: "jp/lobby/Arona_Work_Watch_In_1.ogg",
          zhFile: "zh/lobby/arona_work_watch_in_1.ogg",
          animation: "03",
          text: {
            jp: "うん、よし！今日も良い天気ですね。",
            zh: "嗯，好！今天也是个好天气呢。",
            en: "Mm, alright! It's nice weather today too, isn't it?",
          },
        },
        {
          id: "arona_jp_lobby_016",
          jpFile: "jp/lobby/Arona_Work_Talk_5.ogg",
          zhFile: "zh/lobby/arona_work_talk_5.ogg",
          animation: "05",
          text: {
            jp: "たまには身体のことも考えないと、先生の健康が心配です！",
            zh: "偶尔也得顾及一下身体才行，我很担心老师的健康呢！",
            en: "You need to think about your health once in a while too—I'm worried about you, Sensei!",
          },
        },
        {
          id: "arona_jp_lobby_034",
          jpFile: "jp/lobby/Arona_Work_PlanaWatchSky_In_1_1.ogg",
          zhFile: "zh/lobby/arona_work_planawatchsky_in_1_1.ogg",
          animation: "20",
          text: {
            jp: "あれ、見えますか？プラナちゃん？",
            zh: "小普拉娜，你看到那个了吗？",
            en: "Hey, can you see that, Plana?",
          },
        },
      ],
      petting: [
        {
          id: "arona_jp_lobby_049",
          jpFile: "jp/lobby/Arona_Work_Sleep_Talk_1.ogg",
          zhFile: "zh/lobby/arona_work_sleep_talk_1.ogg",
          animation: "06",
          text: {
            jp: "先生ったら……。",
            zh: "老师真是的……。",
            en: "Oh, Sensei...",
          },
        },
        {
          id: "arona_jp_lobby_044",
          jpFile: "jp/lobby/Arona_Work_Sleep_Exit_1.ogg",
          zhFile: "zh/lobby/arona_work_sleep_exit_1.ogg",
          animation: "18",
          text: {
            jp: "んっ、うひゃっ？",
            zh: "唔、呜呀？",
            en: "Mmm, wah?!",
          },
        },
        {
          id: "arona_jp_lobby_045",
          jpFile: "jp/lobby/Arona_Work_Sleep_Exit_2.ogg",
          zhFile: "zh/lobby/arona_work_sleep_exit_2.ogg",
          animation: "19",
          text: {
            jp: "あひゃっ！？",
            zh: "啊呀！？",
            en: "Ahyaa?!",
          },
        },
        {
          id: "arona_jp_lobby_033",
          jpFile: "jp/lobby/Arona_Work_PlanaSitPeek_In_1_1.ogg",
          zhFile: "zh/lobby/arona_work_planasitpeek_in_1_1.ogg",
          animation: "14",
          text: {
            jp: "じー",
            zh: "盯——",
            en: "*stare...*",
          },
        },
        {
          id: "arona_jp_lobby_054",
          jpFile: "jp/lobby/Arona_Work_Sleep_Talk_6.ogg",
          zhFile: "zh/lobby/arona_work_sleep_talk_6.ogg",
          animation: "16",
          text: {
            jp: "先生、ちゃんとしてください……。",
            zh: "老师，请振作一点啦……。",
            en: "Sensei, please get it together...",
          },
        },
      ],
      thinking: [
        {
          id: "arona_jp_lobby_032",
          jpFile: "jp/lobby/Arona_Work_In_4.ogg",
          zhFile: "zh/lobby/arona_work_in_4.ogg",
          animation: "02",
          text: {
            jp: "私が先生のお仕事を手伝います！",
            zh: "我来帮老师处理工作！",
            en: "I'll help you with your work, Sensei!",
          },
        },
        {
          id: "arona_jp_battle_014",
          jpFile: "jp/battle/Arona_R53_MainScenario_Battle_5.ogg",
          zhFile: "zh/battle/arona_r53_mainscenario_battle_5.ogg",
          animation: "22",
          text: {
            jp: "発射準備完了！先生！指示をお願いします！",
            zh: "发射准备完毕！老师！请下达指示！",
            en: "Ready to fire! Sensei, please give the order!",
          },
        },
        {
          id: "arona_jp_other_009",
          jpFile: "jp/other/Tutorial_250004_01.ogg",
          zhFile: null,
          animation: "25",
          text: {
            jp: "一筋縄ではいかない任務だと思いますが、アロナが精一杯サポートします！",
            zh: "虽然这会是不容小觑的需求，但阿罗娜会全力支援您的！",
            en: "I know these tasks won't be easy, but Arona will support you with everything she's got!",
          },
        },
      ],
      success: [
        {
          id: "arona_jp_battle_009",
          jpFile: "jp/battle/Arona_R53_2_Battle_Win_1.ogg",
          zhFile: "zh/battle/arona_r53_2_battle_win_1.ogg",
          animation: "25",
          text: {
            jp: "やりました！先生！",
            zh: "我们做到了！老师！",
            en: "We did it, Sensei!",
          },
        },
        {
          id: "arona_jp_battle_010",
          jpFile: "jp/battle/Arona_R53_2_Battle_Win_2.ogg",
          zhFile: "zh/battle/arona_r53_2_battle_win_2.ogg",
          animation: "32",
          text: {
            jp: "私たちの勝利です！！",
            zh: "是我们的胜利！！",
            en: "Victory is ours!!",
          },
        },
        {
          id: "arona_jp_battle_002",
          jpFile: "jp/battle/Arona_R53_2_Battle_in_2_2.ogg",
          zhFile: "zh/battle/arona_r53_2_battle_in_2_2.ogg",
          animation: "12",
          text: {
            jp: "私たちは負けません！",
            zh: "我们不会输的！",
            en: "We won't lose!",
          },
        },
      ],
      warning: [
        {
          id: "arona_jp_battle_006",
          jpFile: "jp/battle/Arona_R53_2_Battle_Warning_1_3.ogg",
          zhFile: "zh/battle/arona_r53_2_battle_warning_1_3.ogg",
          animation: "04",
          text: {
            jp: "き、気をつけてください……！何か、きます！",
            zh: "小、小心……！额度告警要来啦！",
            en: "B-be careful...! A quota alert is coming!",
          },
        },
        {
          id: "arona_jp_battle_003",
          jpFile: "jp/battle/Arona_R53_2_Battle_Phase2_2.ogg",
          zhFile: "zh/battle/arona_r53_2_battle_phase2_2.ogg",
          animation: "07",
          text: {
            jp: "相手の雰囲気が変わりました！気をつけてください！",
            zh: "额度水位变危险了！请小心！",
            en: "The quota gauge is getting tense! Be careful!",
          },
        },
        {
          id: "arona_jp_lobby_017",
          jpFile: "jp/lobby/Arona_Work_Talk_6.ogg",
          zhFile: "zh/lobby/arona_work_talk_6.ogg",
          animation: "28",
          text: {
            jp: "うわぁ……。ものすごい量の仕事ですね。",
            zh: "哇啊……。真是惊人的工作量呢。",
            en: "Whoa... That is an incredible amount of work.",
          },
        },
        {
          id: "arona_jp_battle_005",
          jpFile: "jp/battle/Arona_R53_2_Battle_Warning_1_2.ogg",
          zhFile: "zh/battle/arona_r53_2_battle_warning_1_2.ogg",
          animation: "15",
          text: {
            jp: "何か対策は……",
            zh: "有什么省额度的对策吗……",
            en: "Do we have any countermeasure...",
          },
        },
      ],
      error: [
        {
          id: "arona_jp_battle_011",
          jpFile: "jp/battle/Arona_R53_2_Defeat_1.ogg",
          zhFile: "zh/battle/arona_r53_2_defeat_1.ogg",
          animation: "08",
          text: {
            jp: "一旦下がって、体勢を整えましょう！",
            zh: "先回退一下，重整旗鼓吧！",
            en: "Let's fall back for now and regroup!",
          },
        },
        {
          id: "arona_jp_battle_012",
          jpFile: "jp/battle/Arona_R53_2_Defeat_2.ogg",
          zhFile: "zh/battle/arona_r53_2_defeat_2.ogg",
          animation: "29",
          text: {
            jp: "退却して立て直しましょう！",
            zh: "撤退检查日志重整阵势吧！",
            en: "Let's retreat and reorganize!",
          },
        },
        {
          id: "arona_jp_battle_020",
          jpFile: "jp/battle/Arona_R53_MainScenario_Battle_18.ogg",
          zhFile: "zh/battle/arona_r53_mainscenario_battle_18.ogg",
          animation: "30",
          text: {
            jp: "せ、先生……！？",
            zh: "老、老师……！？",
            en: "S-Sensei...?!",
          },
        },
        {
          id: "arona_jp_other_310",
          jpFile: "jp/other/Arona_Defeat.ogg",
          zhFile: null,
          animation: "15",
          text: {
            jp: "ま、負けちゃいました。でも、次があります。",
            zh: "这、这次跑挂了……不过，还有下一次！",
            en: "W-We lost this run... But there's always next time!",
          },
        },
      ],
      idle: [
        {
          id: "arona_jp_lobby_022",
          jpFile: "jp/lobby/Arona_Work_Watch_In_1.ogg",
          zhFile: "zh/lobby/arona_work_watch_in_1.ogg",
          animation: "03",
          text: {
            jp: "うん、よし！今日も良い天気ですね。",
            zh: "嗯，好！今天也是个好天气呢。",
            en: "Mm, alright! It's nice weather today too, isn't it?",
          },
        },
        {
          id: "arona_jp_lobby_023",
          jpFile: "jp/lobby/Arona_Work_Watch_In_2.ogg",
          zhFile: "zh/lobby/arona_work_watch_in_2.ogg",
          animation: "24",
          text: {
            jp: "うーん…雨、降るのかな。",
            zh: "唔……会下雨吗。",
            en: "Hmm... I wonder if it's going to rain.",
          },
        },
        {
          id: "arona_jp_lobby_024",
          jpFile: "jp/lobby/Arona_Work_Watch_Talk_1.ogg",
          zhFile: "zh/lobby/arona_work_watch_talk_1.ogg",
          animation: "01",
          text: {
            jp: "遥か空の向こうには、何があるんだろう……。",
            zh: "在遥远的天空彼端，究竟有着什么呢……。",
            en: "I wonder what lies far beyond the sky...",
          },
        },
        {
          id: "arona_jp_lobby_016",
          jpFile: "jp/lobby/Arona_Work_Talk_5.ogg",
          zhFile: "zh/lobby/arona_work_talk_5.ogg",
          animation: "05",
          text: {
            jp: "たまには身体のことも考えないと、先生の健康が心配です！",
            zh: "偶尔也得顾及一下身体才行，我很担心老师的健康呢！",
            en: "You need to think about your health once in a while too—I'm worried about you, Sensei!",
          },
        },
        {
          id: "arona_jp_lobby_052",
          jpFile: "jp/lobby/Arona_Work_Sleep_Talk_4.ogg",
          zhFile: "zh/lobby/arona_work_sleep_talk_4.ogg",
          animation: "13",
          text: {
            jp: "居眠りしているわけではないですよぉ…むにゃ。",
            zh: "我才没有在打瞌睡哦……唔喵。",
            en: "I'm not dozing off or anything... mnyaa.",
          },
        },
        {
          id: "arona_jp_lobby_047",
          jpFile: "jp/lobby/Arona_Work_Sleep_In_1.ogg",
          zhFile: "zh/lobby/arona_work_sleep_in_1.ogg",
          animation: "23",
          text: {
            jp: "むにゃ、イチゴミルクは…うひひ。",
            zh: "唔喵，草莓牛奶就……嘿嘿嘿。",
            en: "Mnyaa, the strawberry milk is... hehe.",
          },
        },
        {
          id: "arona_jp_lobby_007",
          jpFile: "jp/lobby/Arona_Academy_Talk_5.ogg",
          zhFile: "zh/lobby/arona_academy_talk_5.ogg",
          animation: "26",
          text: {
            jp: "先生のお仕事はこんなにハードなものなんですね……。",
            zh: "老师的工作原来这么辛苦啊……。",
            en: "Being a Sensei really is tough work, isn't it...",
          },
        },
        {
          id: "arona_jp_lobby_040",
          jpFile: "jp/lobby/Arona_Work_Sit_In_1.ogg",
          zhFile: "zh/lobby/arona_work_sit_in_1.ogg",
          animation: "11",
          text: {
            jp: "ルンルン〜♬",
            zh: "啦啦啦～♬",
            en: "La la la~♬",
          },
        },
        {
          id: "arona_jp_lobby_085",
          jpFile: "jp/lobby/arona_work_watering_talk_2.ogg",
          zhFile: null,
          animation: "22",
          text: {
            jp: "どんなお花が咲くのでしょう？",
            zh: "会开出什么样的花呢？",
            en: "I wonder what kind of flower will bloom?",
          },
        },
      ],
    },
    easterEggs: {
      dual: [
        {
          id: "arona_egg_dual_1",
          jpFile: "jp/lobby/Arona_Work_Talk_4.ogg",
          zhFile: "zh/lobby/arona_work_talk_4.ogg",
          animation: "21",
          text: {
            zh: "老师，同时打开两个 Harness 双线并行吗？阿罗娜也会打起十二分精神帮您盯着额度的！",
            jp: "先生、二つの Harness を同時稼働ですね？アロナも気合を入れてクォータを見守ります！",
            en: "Running two Harnesses in parallel, Sensei? Arona will stay extra sharp and watch both quotas for you!",
          },
        },
        {
          id: "arona_egg_dual_2",
          jpFile: "jp/lobby/Arona_Work_Talk_7_1.ogg",
          zhFile: "zh/lobby/arona_work_talk_7_1.ogg",
          animation: "22",
          text: {
            zh: "哇哦，左右开弓双线并行！老师今天是在赶什么超级大工程吗？",
            jp: "わぁ、二刀流で並列進行ですね！先生、今日はすごい大プロジェクトですか？",
            en: "Whoa, dual-wielding in parallel! Working on a massive project today, Sensei?",
          },
        },
        {
          id: "arona_egg_dual_3",
          jpFile: "jp/lobby/Arona_Work_In_4.ogg",
          zhFile: "zh/lobby/arona_work_in_4.ogg",
          animation: "25",
          text: {
            zh: "同时指挥两位 AI 助手……不愧是夏莱最可靠的老师！",
            jp: "二人の AI アシスタントを同時指揮……さすがシャーレで一番頼れる先生です！",
            en: "Commanding two AI assistants at once... Just what I'd expect from Schale's most reliable Sensei!",
          },
        },
      ],
      triple: [
        {
          id: "arona_egg_triple_1",
          jpFile: "jp/battle/Arona_R53_MainScenario_Battle_1.ogg",
          zhFile: "zh/battle/arona_r53_mainscenario_battle_1.ogg",
          animation: "21",
          text: {
            zh: "呜哇！Antigravity、Codex、DeepSeek 全开了？！夏莱今天是要展开总力战了吗，老师！",
            jp: "うわっ！Antigravity・Codex・DeepSeek 全部起動ですか！？先生、今日は総力戦ですね！",
            en: "Whoa! Antigravity, Codex, and DeepSeek all online?! Is today a Total Assault at Schale, Sensei?!",
          },
        },
        {
          id: "arona_egg_triple_2",
          jpFile: "jp/lobby/Arona_Work_Talk_6.ogg",
          zhFile: "zh/lobby/arona_work_talk_6.ogg",
          animation: "28",
          text: {
            zh: "三、三个 Harness 同时在线？！老师，什亭之匣的算力表都要转冒烟啦！",
            jp: "み、三つの Harness が同時稼働！？先生、シッテムの箱のメーターから煙が出そうです！",
            en: "Th-three Harnesses online at once?! Sensei, the Shittim Chest's gauges are about to overheat!",
          },
        },
      ],
      themeConflict: [
        {
          id: "arona_egg_conflict_1",
          jpFile: "jp/lobby/Arona_Work_PlanaWatchSky_In_1_1.ogg",
          zhFile: "zh/lobby/arona_work_planawatchsky_in_1_1.ogg",
          animation: "27",
          text: {
            zh: "诶？这边是白天、那边却是黑夜……阿罗娜和普拉娜都要忙着来回换班啦，老师！",
            jp: "えっ？こっちは昼で、あっちは夜……アロナとプラナちゃん、シフト交代で大忙しです、先生！",
            en: "Huh? Daytime here and nighttime over there... Plana and I are going to be swapping shifts nonstop, Sensei!",
          },
        },
        {
          id: "arona_egg_conflict_2",
          jpFile: "jp/lobby/Arona_Work_PlanaWatchSky_Talk_1_1.ogg",
          zhFile: "zh/lobby/arona_work_planawatchsky_talk_1_1.ogg",
          animation: "20",
          text: {
            zh: "一半晴空一半星空……老师这是在同时跨越两个时区写代码吗？",
            jp: "半分は青空、半分は星空……先生、二つのタイムゾーンをまたいでコーディング中ですか？",
            en: "Half clear sky, half starry night... Are you coding across two time zones at once, Sensei?",
          },
        },
      ],
    },
  },
  plana: {
    id: "plana",
    displayName: "普拉娜",
    englishName: "P.L.A.N.A",
    themeVariant: "night",
    skelUrl: "/assets/spine/plana/plana_spr.skel",
    atlasUrl: "/assets/spine/plana/plana_spr.atlas",
    idleAnimationName: "Idle_01",
    eyeCloseAnimationName: "Eye_Close_01",
    rightEyeBone: "R_Eye_01",
    leftEyeBone: "L_Eye_01",
    frontHeadBone: "Head_Rot",
    backHeadBone: "Head_Back",
    eyeRotationAngle: 97.331,
    stateAnimations: {
      idle: null,
      thinking: "01",
      warning: "06",
      error: "13",
      offline: "99",
      success: "15",
      petting: "17",
      pressed: "14",
      dragged: "07",
      multi_harness: "09",
      theme_conflict: "20",
    },
    scenes: {
      startup: [
        {
          id: "plana_jp_lobby_012",
          jpFile: "jp/lobby/NP0035_Work_In_1_1.ogg",
          zhFile: "zh/lobby/np0035_work_in_1_1.ogg",
          animation: "00",
          text: {
            jp: "接続確認。",
            zh: "确认连接。",
            en: "Connection confirmed.",
          },
        },
        {
          id: "plana_jp_lobby_013",
          jpFile: "jp/lobby/NP0035_Work_In_1_2.ogg",
          zhFile: "zh/lobby/np0035_work_in_1_2.ogg",
          animation: "03",
          text: {
            jp: "お待ちしておりました。",
            zh: "等您很久了。",
            en: "I have been waiting for you.",
          },
        },
        {
          id: "plana_jp_lobby_014",
          jpFile: "jp/lobby/NP0035_Work_In_2.ogg",
          zhFile: "zh/lobby/np0035_work_in_2.ogg",
          animation: "01",
          text: {
            jp: "お仕事を始める時間です。",
            zh: "是开始工作的时间了。",
            en: "It is time to begin work.",
          },
        },
        {
          id: "plana_jp_other_022",
          jpFile: "jp/other/np0035_academy_in_1.ogg",
          zhFile: null,
          animation: "15",
          text: {
            jp: "おかえりなさい、先生。お仕事を選んでください。",
            zh: "欢迎回来，老师。请选择要进行的工作。",
            en: "Welcome back, Sensei. Please choose a task.",
          },
        },
        {
          id: "plana_jp_other_025",
          jpFile: "jp/other/np0035_academy_talk_2.ogg",
          zhFile: null,
          animation: "03",
          text: {
            jp: "タスクがお待ちです。私は先生をサポートします。",
            zh: "待办需求在等着您。我来为老师提供帮助。",
            en: "Your tasks are waiting for you. I will support you, Sensei.",
          },
        },
      ],
      click: [
        {
          id: "plana_jp_other_007",
          jpFile: "jp/other/Tutorial_260004_01.ogg",
          zhFile: null,
          animation: "04",
          text: {
            jp: "コード量が増えるほど、強力なバグが登場します。",
            zh: "随着代码量的提升，会出现更加强大的 BUG。",
            en: "The larger the codebase grows, the more powerful the bugs that appear.",
          },
        },
        {
          id: "plana_jp_other_002",
          jpFile: "jp/other/Tutorial_260001_02.ogg",
          zhFile: null,
          animation: "01",
          text: {
            jp: "開発とは、段階によって強くなるバグと戦う任務です。",
            zh: "写代码，就是挑战随迭代阶段逐渐变强的 BUG 的任务。",
            en: "Coding is a mission where you battle bugs that grow stronger with each stage.",
          },
        },
        {
          id: "plana_jp_lobby_016",
          jpFile: "jp/lobby/NP0035_Work_In_4.ogg",
          zhFile: "zh/lobby/np0035_work_in_4.ogg",
          animation: "02",
          text: {
            jp: "待機中、解決しなければならない作業が多数存在しています。",
            zh: "待机中，存在大量待解决事件。",
            en: "Standing by. There are numerous tasks that must be resolved.",
          },
        },
        {
          id: "plana_jp_lobby_031",
          jpFile: "jp/lobby/NP0035_Work_Talk_4.ogg",
          zhFile: "zh/lobby/np0035_work_talk_4.ogg",
          animation: "14",
          text: {
            jp: "混乱。理解できない行動です。突かないでください、故障します。",
            zh: "混乱，无法理解的行为。请不要再戳我了，会故障的。",
            en: "Confusion. Incomprehensible behavior. Please do not poke me; I will malfunction.",
          },
        },
        {
          id: "plana_jp_lobby_032",
          jpFile: "jp/lobby/NP0035_Work_Talk_5.ogg",
          zhFile: "zh/lobby/np0035_work_talk_5.ogg",
          animation: "02",
          text: {
            jp: "理解しました。先生は今、特にやるべきことはないですね。暇なんですね。",
            zh: "理解了。老师现在没有特别要做的事情呢，很闲呢。",
            en: "Understood. You have nothing in particular to do right now, Sensei. You are free.",
          },
        },
        {
          id: "plana_jp_lobby_019",
          jpFile: "jp/lobby/NP0035_Work_PlanaSitPeek_Talk_1.ogg",
          zhFile: "zh/lobby/np0035_work_planasitpeek_talk_1.ogg",
          animation: "18",
          text: {
            jp: "視線を感じます。",
            zh: "感受到了视线。",
            en: "I feel someone watching.",
          },
        },
        {
          id: "plana_jp_lobby_036",
          jpFile: "jp/lobby/NP0035_Work_Umbrella_Talk_2.ogg",
          zhFile: "zh/lobby/np0035_work_umbrella_talk_2.ogg",
          animation: "18",
          text: {
            jp: "私も……一緒に……",
            zh: "我也……一起……",
            en: "I will... come along too...",
          },
        },
      ],
      petting: [
        {
          id: "plana_jp_lobby_031",
          jpFile: "jp/lobby/NP0035_Work_Talk_4.ogg",
          zhFile: "zh/lobby/np0035_work_talk_4.ogg",
          animation: "14",
          text: {
            jp: "混乱。理解できない行動です。突かないでください、故障します。",
            zh: "混乱，无法理解的行为。请不要再戳我了，会故障的。",
            en: "Confusion. Incomprehensible behavior. Please do not poke me; I will malfunction.",
          },
        },
        {
          id: "plana_jp_lobby_019",
          jpFile: "jp/lobby/NP0035_Work_PlanaSitPeek_Talk_1.ogg",
          zhFile: "zh/lobby/np0035_work_planasitpeek_talk_1.ogg",
          animation: "17",
          text: {
            jp: "視線を感じます。",
            zh: "感受到了视线。",
            en: "I feel someone watching.",
          },
        },
        {
          id: "plana_jp_lobby_020",
          jpFile: "jp/lobby/NP0035_Work_PlanaSitPeek_Talk_2.ogg",
          zhFile: "zh/lobby/np0035_work_planasitpeek_talk_2.ogg",
          animation: "12",
          text: {
            jp: "困ります。",
            zh: "困扰。",
            en: "Please refrain; it is troubling.",
          },
        },
        {
          id: "plana_jp_lobby_036",
          jpFile: "jp/lobby/NP0035_Work_Umbrella_Talk_2.ogg",
          zhFile: "zh/lobby/np0035_work_umbrella_talk_2.ogg",
          animation: "17",
          text: {
            jp: "私も……一緒に……",
            zh: "我也……一起……",
            en: "I will... come along too...",
          },
        },
      ],
      thinking: [
        {
          id: "plana_jp_other_008",
          jpFile: "jp/other/Tutorial_260004_02.ogg",
          zhFile: null,
          animation: "01",
          text: {
            jp: "こちらでエラー情報を事前に確認し、修正の準備をしましょう。",
            zh: "在这里事先确认报错与上下文的情报，做好排查准备吧。",
            en: "Let us check the error intel here beforehand and prepare the fix.",
          },
        },
        {
          id: "plana_jp_lobby_011",
          jpFile: "jp/lobby/NP0035_Work_Cabinet_Talk_2.ogg",
          zhFile: "zh/lobby/np0035_work_cabinet_talk_2.ogg",
          animation: "01",
          text: {
            jp: "うん……そういう構造なんですね。",
            zh: "嗯……原来是这种代码构造呢。",
            en: "Hmm... So that is how the architecture is structured.",
          },
        },
        {
          id: "plana_jp_lobby_010",
          jpFile: "jp/lobby/NP0035_Work_Cabinet_Talk_1.ogg",
          zhFile: "zh/lobby/np0035_work_cabinet_talk_1.ogg",
          animation: "02",
          text: {
            jp: "うん……なるほど。",
            zh: "嗯……原来如此。",
            en: "Hmm... I see.",
          },
        },
        {
          id: "plana_jp_other_021",
          jpFile: "jp/other/main_104000_010.ogg",
          zhFile: null,
          animation: "03",
          text: {
            jp: "はじめましょう。あなたと私……私たちの、奇跡を。",
            zh: "开始吧。你与我……属于我们的，一次跑通的奇迹。",
            en: "Let us begin. You and I... our first-try miracle.",
          },
        },
      ],
      success: [
        {
          id: "plana_jp_lobby_062",
          jpFile: "jp/lobby/NP0035_MultiFloorRaid_Enter_1_1.ogg",
          zhFile: null,
          animation: "15",
          text: {
            jp: "認証完了。",
            zh: "校验通过。",
            en: "Verification complete.",
          },
        },
        {
          id: "plana_jp_other_026",
          jpFile: "jp/other/np0035_academy_talk_3.ogg",
          zhFile: null,
          animation: "16",
          text: {
            jp: "先生は……いつも通りですね。安心しました。",
            zh: "老师……和往常一样稳呢。安心了。",
            en: "You are... just as steady as usual, Sensei. I am relieved.",
          },
        },
        {
          id: "plana_jp_lobby_009",
          jpFile: "jp/lobby/NP0035_Work_Cabinet_In_2.ogg",
          zhFile: "zh/lobby/np0035_work_cabinet_in_2.ogg",
          animation: "03",
          text: {
            jp: "そういうことですね。",
            zh: "原来如此，步骤已落盘。",
            en: "I see, so that is how it is.",
          },
        },
        {
          id: "plana_jp_other_020",
          jpFile: "jp/other/main_104000_009.ogg",
          zhFile: null,
          animation: "15",
          text: {
            jp: "……ありがとうございます。",
            zh: "……辛苦了，谢谢老师。",
            en: "...Thank you, Sensei.",
          },
        },
      ],
      warning: [
        {
          id: "plana_jp_other_010",
          jpFile: "jp/other/Tutorial_260006_01.ogg",
          zhFile: null,
          animation: "12",
          text: {
            jp: "決まった期間内に最上段階まで挑戦することは、簡単ではないと思いますが。",
            zh: "在有限的额度周期内推进到最后阶段，我认为并不是一件容易的事情。",
            en: "Pushing to the final stage within a limited quota window will not be easy, I believe.",
          },
        },
        {
          id: "plana_jp_battle_004",
          jpFile: "jp/battle/NP0035_R53_MainScenario_Battle_2.ogg",
          zhFile: "zh/battle/np0035_r53_mainscenario_battle_2.ogg",
          animation: "06",
          text: {
            jp: "目標の識別を完了、最終局面、緊急対応が必要。",
            zh: "目标识别结束，额度进入最终局面，需要紧急应对。",
            en: "Target identification complete. Final quota phase; emergency response required.",
          },
        },
        {
          id: "plana_jp_battle_001",
          jpFile: "jp/battle/NP0035_R53_2_Battle_in_1_1.ogg",
          zhFile: "zh/battle/np0035_r53_2_battle_in_1_1.ogg",
          animation: "10",
          text: {
            jp: "目標を識別、シッテムの箱を確認。対応レベルを最大に設定します。",
            zh: "目标已识别，什亭之匣确认。将额度监控等级设置为最高。",
            en: "Target identified. Shittim Chest confirmed. Setting response level to maximum.",
          },
        },
      ],
      error: [
        {
          id: "plana_jp_other_015",
          jpFile: "jp/other/main_104000_001.ogg",
          zhFile: null,
          animation: "11",
          text: {
            jp: "――修正する方法は、あります。",
            zh: "——修复的办法，是有的。",
            en: "—There is a way to fix it.",
          },
        },
        {
          id: "plana_jp_other_013",
          jpFile: "jp/other/np0035_bossoperator_2.ogg",
          zhFile: null,
          animation: "10",
          text: {
            jp: "確認。適切な範囲を切り出し、エラーに対応してください。",
            zh: "确认。请隔离合适的排查范围，应对本次报错。",
            en: "Confirmed. Please isolate an appropriate scope and respond to the error.",
          },
        },
        {
          id: "plana_jp_battle_005",
          jpFile: "jp/battle/NP0035_R53_MainScenario_Battle_7.ogg",
          zhFile: "zh/battle/np0035_r53_mainscenario_battle_7.ogg",
          animation: "13",
          text: {
            jp: "ウトナピシュティムよりエネルギーを探知、回避を！",
            zh: "侦测到异常堆栈冲击，请立即回避排查！",
            en: "Anomalous energy spike detected. Take evasive action!",
          },
        },
        {
          id: "plana_jp_lobby_020",
          jpFile: "jp/lobby/NP0035_Work_PlanaSitPeek_Talk_2.ogg",
          zhFile: "zh/lobby/np0035_work_planasitpeek_talk_2.ogg",
          animation: "12",
          text: {
            jp: "困ります。",
            zh: "这下有点困扰了。",
            en: "This is troubling.",
          },
        },
      ],
      idle: [
        {
          id: "plana_jp_lobby_036",
          jpFile: "jp/lobby/NP0035_Work_Umbrella_Talk_2.ogg",
          zhFile: "zh/lobby/np0035_work_umbrella_talk_2.ogg",
          animation: "18",
          text: {
            jp: "私も……一緒に……",
            zh: "我也……一起……",
            en: "I will... come along too...",
          },
        },
        {
          id: "plana_jp_lobby_034",
          jpFile: "jp/lobby/NP0035_Work_Umbrella_In_1.ogg",
          zhFile: "zh/lobby/np0035_work_umbrella_in_1.ogg",
          animation: "02",
          text: {
            jp: "雨が降ったらこれで……",
            zh: "要是下雨了就用这个……",
            en: "If it rains, with this...",
          },
        },
        {
          id: "plana_jp_lobby_035",
          jpFile: "jp/lobby/NP0035_Work_Umbrella_Talk_1.ogg",
          zhFile: "zh/lobby/np0035_work_umbrella_talk_1.ogg",
          animation: "08",
          text: {
            jp: "役に立つのでしょうか……",
            zh: "能给到帮助吗……",
            en: "Will this be of use...?",
          },
        },
        {
          id: "plana_jp_lobby_032",
          jpFile: "jp/lobby/NP0035_Work_Talk_5.ogg",
          zhFile: "zh/lobby/np0035_work_talk_5.ogg",
          animation: "02",
          text: {
            jp: "理解しました。先生は今、特にやるべきことはないですね。暇なんですね。",
            zh: "理解了。老师现在没有特别要做的事情呢，很闲呢。",
            en: "Understood. You have nothing in particular to do right now, Sensei. You are free.",
          },
        },
        {
          id: "plana_jp_lobby_005",
          jpFile: "jp/lobby/NP0035_Work_AronaSleepSit_In_2_2.ogg",
          zhFile: "zh/lobby/np0035_work_aronasleepsit_in_2_2.ogg",
          animation: "08",
          text: {
            jp: "先輩、そろそろ起きないと。",
            zh: "前辈，差不多该起床了。",
            en: "Senpai, it's about time to wake up.",
          },
        },
        {
          id: "plana_jp_lobby_004",
          jpFile: "jp/lobby/NP0035_Work_AronaSleepSit_In_1_2.ogg",
          zhFile: "zh/lobby/np0035_work_aronasleepsit_in_1_2.ogg",
          animation: "05",
          text: {
            jp: "イチゴミルク？",
            zh: "草莓牛奶？",
            en: "Strawberry milk?",
          },
        },
        {
          id: "plana_jp_lobby_022",
          jpFile: "jp/lobby/NP0035_Work_PlanaWatchSky_In_1_2.ogg",
          zhFile: "zh/lobby/np0035_work_planawatchsky_in_1_2.ogg",
          animation: "03",
          text: {
            jp: "あれのことですか？先輩。",
            zh: "是那个东西吗？前辈。",
            en: "Do you mean that one, Senpai?",
          },
        },
        {
          id: "plana_jp_lobby_070",
          jpFile: "jp/lobby/np0035_work_watchpot_talk_1.ogg",
          zhFile: null,
          animation: "16",
          text: {
            jp: "……もう少し、見守りましょう。",
            zh: "……再多照顾一下吧。",
            en: "...Let us watch over it a little longer.",
          },
        },
      ],
    },
    easterEggs: {
      // voices.md L76-79：067 专供双开，066/068 协作多开
      dual: [
        {
          id: "plana_jp_lobby_067",
          jpFile: "jp/lobby/NP0035_MultiFloorRaid_Idle_3.ogg",
          zhFile: null,
          animation: "09",
          text: {
            zh: "双端并行确认。现在的我是无敌的，比平时要强一倍。",
            jp: "二系統並列を確認。今の私は無敵です、普段の二倍は強いです。",
            en: "Dual Harness confirmed. Right now, I am invincible—twice as strong as usual.",
          },
        },
        {
          id: "plana_jp_lobby_066",
          jpFile: "jp/lobby/NP0035_MultiFloorRaid_Idle_2.ogg",
          zhFile: null,
          animation: "01",
          text: {
            zh: "双端引擎待机中。老师，请下指令。",
            jp: "二系統待機中。先生、ご命令を。",
            en: "Dual engines standing by, Sensei. Awaiting your orders.",
          },
        },
        {
          id: "plana_jp_lobby_068",
          jpFile: "jp/lobby/NP0035_MultiFloorRaid_Idle_4.ogg",
          zhFile: null,
          animation: "15",
          text: {
            zh: "双开确认。我会和阿罗娜前辈齐心协力，为老师提供支援的。",
            jp: "並列稼働を確認。アロナ先輩と力を合わせて、先生をサポートします。",
            en: "Dual session confirmed. I will combine my strength with Arona Senpai to support you, Sensei.",
          },
        },
      ],
      // voices.md L76：065 专供三开，搭配 L100/L115
      triple: [
        {
          id: "plana_jp_lobby_065",
          jpFile: "jp/lobby/NP0035_MultiFloorRaid_Idle_1.ogg",
          zhFile: null,
          animation: "06",
          text: {
            zh: "三端全开，什亭之匣限制解除。进程「毗列斯·乌撒」限额运行中。",
            jp: "三系統稼働、シッテムの箱・制約解除。プロセス「ペレツ・ウザ」限定稼働中。",
            en: "All three Harnesses online—Shittim Chest restrictions lifted. Process 'Perez-Uzzah' operating within limits.",
          },
        },
        {
          id: "plana_jp_other_001",
          jpFile: "jp/other/Tutorial_260001_01.ogg",
          zhFile: null,
          animation: "10",
          text: {
            zh: "Antigravity、Codex、DeepSeek 全部上线。从现在起，正式进入制约解除决战。",
            jp: "三系統すべてオンライン。これより、制約解除決戦に参加できます。",
            en: "Antigravity, Codex, and DeepSeek all online. From now on, we enter Final Restriction Release.",
          },
        },
        {
          id: "plana_jp_other_016",
          jpFile: "jp/other/main_104000_002.ogg",
          zhFile: null,
          animation: "09",
          text: {
            zh: "三线算力汇合。现在开始将你与我的力量合二为一，创造一次通过的奇迹。",
            jp: "三系統統合。今からあなたと私の力をあわせ、奇跡を起こします。",
            en: "Three-way compute converged. Now combining our power to create a first-try miracle.",
          },
        },
      ],
      themeConflict: [
        {
          id: "plana_jp_lobby_068",
          jpFile: "jp/lobby/NP0035_MultiFloorRaid_Idle_4.ogg",
          zhFile: null,
          animation: "20",
          text: {
            zh: "检测到多端昼夜冲突。我会和阿罗娜前辈齐心协力，按焦点窗口轮流支援老师。",
            jp: "昼夜テーマの競合を検知。アロナ先輩と力を合わせて、フォーカスに応じて先生をサポートします。",
            en: "Day/night theme conflict detected. I will team up with Arona Senpai to support you by active window.",
          },
        },
        {
          id: "plana_jp_other_011",
          jpFile: "jp/other/Tutorial_260006_02.ogg",
          zhFile: null,
          animation: "15",
          text: {
            zh: "一端白昼，一端黑夜。我会和阿罗娜前辈一起，为老师提供支援的。",
            jp: "一方は昼、一方は夜。アロナ先輩と一緒に、先生をサポートします。",
            en: "Day on one side, night on the other. Together with Arona Senpai, I will support you, Sensei.",
          },
        },
      ],
    },
  },
};

function getCharacterSpec(charId) {
  return CHARACTER_SPECS[charId] || CHARACTER_SPECS.arona;
}

/**
 * 从三语文本对象中按目标语言取出文本，缺省时按 zh -> jp -> en 兜底
 * @param {string|{zh?:string,jp?:string,en?:string}} entry
 * @param {"zh"|"jp"|"en"} lang
 */
function resolveLocalizedText(entry, lang) {
  if (!entry) return "";
  if (typeof entry === "string") return entry;
  return entry[lang] || entry.zh || entry.jp || entry.en || "";
}

/**
 * 根据偏好配音语言（jp | zh）解析实际音频相对路径；若偏好 zh 但条目无国服音频，自动回退 jpFile
 * @param {string} charId
 * @param {{ jpFile?: string|null, zhFile?: string|null }} clip
 * @param {"jp"|"zh"} voiceLang
 */
function resolveVoiceAudioUrl(charId, clip, voiceLang) {
  if (!clip) return "";
  const file = voiceLang === "zh" && clip.zhFile ? clip.zhFile : clip.jpFile || clip.zhFile || "";
  if (!file) return "";
  return `/assets/spine/${charId}/audio/${file}`;
}

/**
 * 按场景抽取一条原声台词（自动避免与上一条重复）
 * @param {string} charId
 * @param {string} scene
 * @param {string} [prevId]
 */
function pickSceneEntry(charId, scene, prevId = "") {
  const spec = getCharacterSpec(charId);
  const scenes = spec.scenes || {};
  const pool =
    Array.isArray(scenes[scene]) && scenes[scene].length
      ? scenes[scene]
      : scenes.click || scenes.idle || [];
  if (!pool.length) return null;
  if (pool.length === 1) return pool[0];
  let picked = pool[Math.floor(Math.random() * pool.length)];
  for (let i = 0; i < 4 && picked.id === prevId; i += 1) {
    picked = pool[Math.floor(Math.random() * pool.length)];
  }
  return picked;
}

module.exports = {
  CHARACTER_SPECS,
  getCharacterSpec,
  resolveLocalizedText,
  resolveVoiceAudioUrl,
  pickSceneEntry,
};
