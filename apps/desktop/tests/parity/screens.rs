//! Which files make up a screen, or a part of one, in both clients. What a screen says in one client it says in the
//! other. That does not follow from both having the words somewhere.

/// A path that ends with a slash is a folder.
pub struct Screen {
    pub name: &'static str,
    pub web: &'static [&'static str],
    pub app: &'static [&'static str],
    /// What only one of them says here, although the other one says it elsewhere, with the reason.
    pub only_web: &'static [&'static str],
    pub only_app: &'static [&'static str],
}

/// For the rest of the lines.
const NOTHING: Screen = Screen {
    name: "",
    web: &[],
    app: &[],
    only_web: &[],
    only_app: &[],
};

/// Whatever the server or the media server answers can come up wherever one of them is asked, so these sentences belong
/// to no screen. `account.rs` and `entry.rs` compare them by name.
pub const FAILURES: [&str; 2] = ["messages.apiMessage", "messages.connectMessage"];

/// Files with text that stand for no screen.
pub const WEB_ELSEWHERE: &[&str] = &[
    // Only sentences that the screens take from there.
    "logic/",
    // The page that is recorded. Nobody opens it.
    "egress/",
    // The name of a device that has none.
    "media.ts",
    // The AI participant stands in no meeting yet.
    "ui/ai/",
    // Pages that stay with the browser. `only-web.txt` says why.
    "ui/appLogin/",
    "ui/missing/",
    "ui/password/",
];
pub const APP_ELSEWHERE: &[&str] = &[
    "ui/words.rs",
    "ui/words/",
    // How failures are called.
    "api.rs",
    "call/",
    // The page that the browser shows at the end of a login.
    "login.rs",
    // The AI participant stands in no meeting yet.
    "ui/assistant.rs",
    "ui/assistant/",
    "ui/notes.rs",
    // The web client leaves writing a date to the browser.
    "ui/dates.rs",
];

pub const SCREENS: &[Screen] = &[
    Screen {
        name: "logging in",
        web: &["ui/login/"],
        app: &[
            "ui/login_page.rs",
            "ui/account/dialog.rs",
            "ui/account/form.rs",
            "ui/account/login.rs",
            "ui/account/parts.rs",
            "ui/gate.rs",
        ],
        only_app: &[
            // While the browser has the login. The web client has no such time.
            "やめる",
            // The dialog asks the server what a login means for the call, and says itself if that fails. On the web the call
            // says so.
            "もう一度試す",
            // `parts.rs` has the fields of all forms about accounts.
            "名前",
        ],
        ..NOTHING
    },
    Screen {
        name: "registering",
        web: &[
            "ui/register/",
            "ui/parts/CodeForm.tsx",
            "ui/parts/HomeLink.tsx",
            "ui/useCode.ts",
        ],
        app: &[
            "ui/register.rs",
            "ui/register/",
            "ui/account/code.rs",
            "ui/account/parts.rs",
        ],
        only_web: &[
            // In the app two of the failures of `api.rs`, at each of the steps where they come up.
            "このメールアドレスでは登録できません。登録用リンクを受け取っているときは、そのリンクを貼り付けてください。",
            "登録には登録用リンクが要ります。受け取ったリンクを貼り付けてください。",
        ],
        ..NOTHING
    },
    Screen {
        name: "a forgotten password",
        web: &[
            "ui/forgot/",
            "ui/register/ProofView.tsx",
            "ui/parts/CodeForm.tsx",
            "ui/parts/HomeLink.tsx",
            "ui/useCode.ts",
        ],
        app: &[
            "ui/forgot.rs",
            "ui/register/proof.rs",
            "ui/account/code.rs",
            "ui/account/parts.rs",
        ],
        only_app: &[
            // `parts.rs` has the fields of all forms about accounts.
            "名前",
        ],
        ..NOTHING
    },
    Screen {
        name: "the code from a mail",
        web: &["ui/parts/CodeForm.tsx", "ui/useCode.ts"],
        app: &["ui/account/code.rs"],
        only_app: &[
            // On the web each of the two pages says these to the step.
            "次へ",
            "別のメールアドレスにする",
        ],
        ..NOTHING
    },
    Screen {
        name: "the own settings",
        web: &["ui/settings/"],
        app: &[
            "ui/own_settings.rs",
            "ui/own_settings/",
            "ui/account/parts.rs",
        ],
        ..NOTHING
    },
    Screen {
        name: "the services for texts",
        web: &["ui/services/"],
        app: &["ui/server.rs", "ui/services.rs", "ui/services/"],
        only_web: &[
            // In the app `dialog.rs` makes the field for it, as for every question that asks for it.
            "現在のパスワード",
        ],
        ..NOTHING
    },
    Screen {
        name: "the accounts",
        web: &["ui/accounts/", "ui/useCopyLink.ts"],
        app: &["ui/accounts.rs", "ui/accounts/"],
        ..NOTHING
    },
    Screen {
        name: "the dashboard",
        web: &["ui/home/", "ui/useCopyLink.ts"],
        app: &["ui/home.rs", "ui/pasted.rs"],
        ..NOTHING
    },
    Screen {
        name: "joining by a link",
        web: &["ui/link/"],
        app: &["ui/link.rs", "ui/pasted.rs"],
        ..NOTHING
    },
    Screen {
        name: "creating a meeting",
        web: &["ui/create/"],
        app: &["ui/create.rs"],
        ..NOTHING
    },
    Screen {
        name: "the settings of a meeting",
        web: &[
            "ui/meeting/MeetingPage.tsx",
            "ui/meeting/MeetingSettings.tsx",
            "ui/meeting/MeetingView.tsx",
            "ui/meeting/useMeeting.ts",
            "ui/meeting/usePeople.ts",
            "ui/parts/AccessChoice.tsx",
            "ui/parts/GuestEntryChoice.tsx",
            "ui/useCopyLink.ts",
        ],
        app: &["ui/choice.rs", "ui/meeting.rs", "ui/settings.rs"],
        ..NOTHING
    },
    Screen {
        name: "before joining",
        web: &[
            "ui/JoinPage.tsx",
            "ui/parts/HomeLink.tsx",
            "ui/prejoin/ClosedView.tsx",
            "ui/prejoin/InviteViews.tsx",
            "ui/prejoin/PrejoinPage.tsx",
            "ui/prejoin/PrejoinView.tsx",
            "ui/prejoin/useEntry.ts",
        ],
        app: &["ui/prejoin.rs", "ui/prejoin/"],
        only_web: &[
            // In the app one of the failures of `api.rs`, because it stands where those do.
            "この会議は録画中です。参加すると、あなたの音声と映像も記録されます。",
            // `mediaMessage` knows the screen too, and nobody shares one here.
            "画面共有",
            "画面共有は開始されませんでした。",
        ],
        ..NOTHING
    },
    Screen {
        name: "coming back",
        web: &["ui/prejoin/Returning.tsx", "ui/prejoin/ReturningView.tsx"],
        app: &["ui/returning.rs"],
        ..NOTHING
    },
    Screen {
        name: "after a call",
        web: &["ui/ended/", "ui/parts/HomeLink.tsx"],
        app: &["ui/ended.rs"],
        ..NOTHING
    },
    Screen {
        name: "the recordings",
        web: &["ui/meeting/RecordingsPage.tsx", "ui/records/"],
        app: &["ui/files.rs", "ui/files/", "ui/player.rs", "ui/records.rs"],
        only_web: &[
            // The question before the work on a transcript is stopped. It is made in `ui/transcript/questions.rs`,
            // because the transcript asks it too.
            "ここまでに作った分は消えます。",
            "キャンセル",
            "今の発言録はそのまま残ります。",
            "作り直すのをやめる",
            "作るのをやめる",
            "発言録を作り直すのをやめますか？",
            "発言録を作るのをやめますか？",
        ],
        only_app: &[
            // On the web a transcript is a page of its own. Here it stands on this one, in place of the list.
            "発言録を読み込んでいます…",
            "録画一覧に戻る",
        ],
    },
    Screen {
        name: "a transcript",
        web: &["ui/meeting/TranscriptPage.tsx", "ui/transcript/"],
        app: &["ui/transcript.rs", "ui/transcript/"],
        only_web: &[
            // The function that names several files alike has it. There is one with everybody's voice.
            "{}その{}",
            // `words::transcript::refused` takes them from the words about registering.
            "短い間に続いたため、今は受け付けていません。1分ほど待ってから、もう一度お試しください。",
            "短い間に続いたため、今は受け付けていません。1時間ほど待ってから、もう一度お試しください。",
            "短い間に続いたため、今は受け付けていません。明日、もう一度お試しください。",
        ],
        only_app: &[
            // On the web both are parts of the list of recordings: the question before the work is stopped, and what
            // stands in place of a player.
            "ここまでに作った分は消えます。",
            "今の発言録はそのまま残ります。",
            "作り直すのをやめる",
            "作るのをやめる",
            "発言録を作り直すのをやめますか？",
            "発言録を作るのをやめますか？",
            "ファイルを開けませんでした。もう一度再生してください。",
        ],
    },
    Screen {
        name: "the call: its controls",
        web: &["ui/room/dock/"],
        app: &["ui/room/dock.rs"],
        only_web: &[
            // The small menus beside the microphone and the camera are made in `room/devices.rs`.
            "カメラ",
            "マイク",
            "{}を選択",
        ],
        ..NOTHING
    },
    Screen {
        name: "the call: the pictures",
        web: &["ui/room/floor/", "ui/room/names.ts"],
        app: &["ui/room/floor.rs"],
        only_app: &[
            // For those who do not see the sign beside a name. On the web only the list of people says it.
            "マイクON",
            "ミュート中",
            "発言中",
            "音声なし",
        ],
        ..NOTHING
    },
    Screen {
        name: "the call: the panel",
        web: &["ui/room/panel/", "ui/room/useRequests.ts"],
        app: &["ui/room/panel.rs", "ui/room/requests.rs"],
        only_web: &[
            // Only a browser can refuse to copy. Then it shows the link here.
            "招待リンク",
            // The button is made in `room/remove.rs`, with the question that it opens.
            "{}さんを退出させる",
        ],
        only_app: &[
            // The list has a name of its own, for those who go through the panel without seeing it.
            "参加者",
            // For those who do not see that the waves beside a name move.
            "発言中",
        ],
    },
    Screen {
        name: "the call: its top bar, notices and dialogs",
        web: &[
            "ui/room/CallSettings.tsx",
            "ui/room/Clock.tsx",
            "ui/room/DevicesDialog.tsx",
            "ui/room/Notices.tsx",
            "ui/room/RemoveDialog.tsx",
            "ui/room/RoomPage.tsx",
            "ui/room/RoomView.tsx",
            "ui/room/SettingsDialog.tsx",
            "ui/room/look.ts",
            "ui/room/roof/",
            "ui/room/room.ts",
            "ui/room/roomNotices.ts",
            "ui/room/useCallLogin.ts",
            "ui/room/useDevices.ts",
            "ui/room/useInviting.ts",
            "ui/room/useLook.ts",
            "ui/room/useRecording.ts",
            "ui/room/useRemoval.ts",
            "ui/room/useSpeaker.ts",
            "ui/useCopyLink.ts",
        ],
        app: &[
            "ui/recording.rs",
            "ui/room.rs",
            "ui/room/chip.rs",
            "ui/room/devices.rs",
            "ui/room/notices.rs",
            "ui/room/remove.rs",
            "ui/room/roof.rs",
            "ui/room/settings.rs",
        ],
        only_web: &[
            // The AI participant stands in no meeting yet.
            "{}の発言を止める",
        ],
        only_app: &[
            // The same.
            "{}に質問する…",
            // The small menus beside the microphone and the camera, which open from the controls.
            "{}を選択",
            // The button in the list of people.
            "{}さんを退出させる",
            // The page before joining says it. On the web `JoinPage.tsx` sends people there, and here the call does.
            "長い間接続できませんでした。もう一度参加してください。",
        ],
    },
    Screen {
        name: "dialogs",
        web: &["ui/parts/Dialog.tsx", "ui/parts/Question.tsx"],
        app: &["ui/dialog.rs"],
        ..NOTHING
    },
    Screen {
        name: "choosing devices",
        web: &["ui/parts/Devices.tsx"],
        app: &["ui/devices.rs"],
        only_app: &[
            // The last line of the small menus in a call. On the web it is written there.
            "機器の設定",
        ],
        ..NOTHING
    },
    Screen {
        name: "fields",
        web: &[
            "ui/parts/Field.tsx",
            "ui/parts/LinkField.tsx",
            "ui/parts/PasswordField.tsx",
        ],
        app: &["ui/field.rs", "ui/secret.rs"],
        ..NOTHING
    },
    Screen {
        name: "the invited people",
        web: &["ui/parts/InvitedPeople.tsx"],
        app: &["ui/people_picker.rs"],
        only_web: &[
            // The short word in the field on a phone. No window of the app is that narrow.
            "メールアドレス",
        ],
        ..NOTHING
    },
    Screen {
        name: "what stands on every page",
        web: &[
            "App.tsx",
            "ui/parts/AccountButton.tsx",
            "ui/parts/Brand.tsx",
            "ui/parts/HomeLink.tsx",
            "ui/parts/PageState.tsx",
            "ui/parts/SourceLink.tsx",
        ],
        app: &[
            "ui/account/view.rs",
            "ui/menu.rs",
            "ui/mod.rs",
            "ui/page.rs",
            "ui/page_state.rs",
            "ui/parts.rs",
        ],
        only_app: &[
            // The line about the login on the page before joining stands beside the account menu, in `account/view.rs`.
            "ログイン",
            "別のアカウントでログイン",
            "{}さんでログイン中",
        ],
        ..NOTHING
    },
];
