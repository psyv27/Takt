package app.takt.mobile;

import android.app.Activity;
import android.app.AlertDialog;
import android.content.ClipData;
import android.content.ClipboardManager;
import android.content.res.ColorStateList;
import android.graphics.Canvas;
import android.graphics.Paint;
import android.graphics.drawable.RippleDrawable;
import android.graphics.drawable.StateListDrawable;
import android.graphics.Typeface;
import android.graphics.drawable.GradientDrawable;
import android.os.Bundle;
import android.os.Handler;
import android.os.Looper;
import android.text.InputType;
import android.view.Gravity;
import android.view.View;
import android.view.WindowManager;
import android.widget.*;
import org.json.JSONArray;
import org.json.JSONObject;
import java.text.DateFormat;
import java.util.Date;
import java.util.concurrent.ExecutorService;
import java.util.concurrent.Executors;
import static app.takt.mobile.Api.object;

public final class MainActivity extends Activity {
    // Original approved Takt slate-and-violet palette; mobile uses focused panes.
    private static final int BG=0xff191b26, RAIL=0xff12141e, SIDE=0xff1b1d2b,
            CARD=0xff222433, CHAT=0xff282c37, HEADER=0xff1a1c2b, ROSTER=0xff3f414e,
            SELECT=0xff2f323f, ACCENT=0xff7d76fa, LAVENDER=0xffb9b5ff, GREEN=0xff53e184,
            WHITE=0xfff2f2f9, MUTED=0xffb9bdcb, ERROR=0xffffadae, INK=0xff10121d;
    private final Handler main = new Handler(Looper.getMainLooper());
    private final ExecutorService worker = Executors.newSingleThreadExecutor();
    private final Protocol.Draft draft = new Protocol.Draft();
    private final Runnable poll = this::history;
    private LinearLayout root, page, messages;
    private ScrollView scroll;
    private EditText compose;
    private TextView status, screenHeading;
    private Button currentRail;
    private TextView currentRailName;
    private Button send;
    private Api api;
    private boolean busy, visible, sending, ready, blocked;
    private int generation, failures;
    private long userId, group, channel, lastId;
    private int displayedMessages;
    private String username, groupName;
    private JSONArray communities=new JSONArray();
    private AlertDialog dialog;
    private final VoiceNavigation callNav = new VoiceNavigation();
    private VoiceSession voice;
    private LinearLayout voiceBar;
    private Button joinVoice, micVoice, rosterVoice;
    private TextView voiceTitle, voiceState;
    private LinearLayout voiceRoster;
    private final java.util.Map<Long,Button> voiceRows=new java.util.HashMap<>();
    private android.media.AudioFocusRequest voiceFocus;
    private VoicePreferenceStore preferenceStore;
    private VoiceSettings sound=new VoiceSettings();
    private String soundScope="";
    private boolean soundDirty;
    private final Runnable saveSound=this::saveSoundNow;
    private AlertDialog soundDialog;
    private TextView soundStatus;
    private Button audioVoice,soundMute,soundLeave;
    private static final int MIC_PERMISSION = 201;
    private static final int CAMERA_PERMISSION=202,SCREEN_PERMISSION=203,SCREEN_RESULT=204;
    private MediaSession visual,screenConsent;
    private CameraVisual camera;
    private long visualGroup,visualChannel,shownVisual;
    private String visualName="";
    private int visualEpoch,quality=1;
    private boolean visualJoining,visualPermission;
    private LinearLayout visualBar,visualArea,visualStreams;
    private TextView visualStatus,visualTitle,remoteStatus;
    private Button visualStopBar,remoteRequest,remoteLeft,remoteRight,remoteUp,remoteDown,remoteSend;
    private final java.util.List<Button> remoteKeys=new java.util.ArrayList<>();
    private LinearLayout remoteArea,remoteActions;
    private DesktopViewerWidgets.CharacterField remoteCharacter;
    private final DesktopTarget remoteTarget=new DesktopTarget();
    private long displayedAt;
    private static final String[] DESKTOP_KEYS={"Enter","Tab","Backspace","Delete","Escape","ArrowUp","ArrowDown",
        "ArrowLeft","ArrowRight","Home","End","PageUp","PageDown"};
    private DesktopViewerWidgets.Preview viewer;
    private android.graphics.Bitmap displayed;
    private long displayedStream;
    private long lastVisualStats;
    private final Runnable visualTick=this::renderVisual;
    private final Runnable visualRefresh=this::paintVisual;

    private enum SocialPane { NONE, FRIENDS, OWN, PERSON, DM }
    private SocialPane social=SocialPane.NONE;
    private Runnable socialBack;
    private static final int AVATAR_RESULT=205;
    private int pickerEpoch=-1,dmFailures;
    private boolean avatarPreparing,dmCanSend,dmConflict,dmUnconfirmed;
    private byte[] pendingAvatar;
    private SocialData.Profile currentProfile;
    private FrameLayout socialAvatar;
    private android.graphics.Bitmap socialBitmap;
    private Button avatarChoose,avatarSave,avatarClear;
    private static final class AvatarTile {
        final SocialData.Profile profile;final FrameLayout host;
        android.graphics.Bitmap bitmap;boolean failed;
        AvatarTile(SocialData.Profile profile,FrameLayout host){this.profile=profile;this.host=host;}
    }
    private final java.util.List<AvatarTile> avatarTiles=new java.util.ArrayList<>();
    private boolean avatarTileLoading,friendMessagesTab;
    private final Runnable visibleAvatars=this::loadVisibleAvatars;
    private TextView avatarInfo,socialDisplay;
    private LinearLayout contactRows,conversationRows,lookupRows,dmRows;
    private Button dmOlder,dmSend;
    private long dmPeer;
    private String dmUsername;
    private SocialData.Window dmWindow;
    private final Runnable dmPoll=()->dmHistory(0);

    private int px(int n) { return Math.round(n * getResources().getDisplayMetrics().density); }
    private GradientDrawable shape(int color) {return rounded(color,12);}
    private GradientDrawable rounded(int color,int radius) {
        GradientDrawable d=new GradientDrawable();d.setColor(color);d.setCornerRadius(px(radius));return d;
    }
    private void buttonSurface(Button b,int color,int radius) {
        StateListDrawable states=new StateListDrawable();
        states.addState(new int[]{-android.R.attr.state_enabled},rounded(SELECT,radius));
        GradientDrawable focus=rounded(color,radius);focus.setStroke(px(2),LAVENDER);
        states.addState(new int[]{android.R.attr.state_focused},focus);
        states.addState(new int[0],rounded(color,radius));
        b.setBackground(new RippleDrawable(ColorStateList.valueOf(0x26ffffff),states,null));
    }
    private void padded(View v,int x,int y){v.setPadding(px(x),px(y),px(x),px(y));}
    private void panel(LinearLayout owner,View child,int marginX,int marginY,boolean fill){
        LinearLayout.LayoutParams p=new LinearLayout.LayoutParams(-1,fill?0:-2,fill?1f:0f);
        p.setMargins(px(marginX),px(marginY),px(marginX),0);owner.addView(child,p);
    }
    private View mark(int size){
        View icon=new View(this){
            final Paint p=new Paint(Paint.ANTI_ALIAS_FLAG);
            @Override protected void onDraw(Canvas c){
                super.onDraw(c);
                float r=Math.min(getWidth(),getHeight())/2f,x=getWidth()/2f,y=getHeight()/2f;
                p.setStyle(Paint.Style.FILL);p.setColor(ACCENT);c.drawCircle(x,y,r,p);
                p.setColor(WHITE);p.setStrokeWidth(r/8f);p.setStrokeCap(Paint.Cap.ROUND);
                float[] h={.29f,.54f,.78f,.43f,.23f};for(int i=0;i<h.length;i++){
                    float xx=x+(i-2)*r*.28f;c.drawLine(xx,y-r*h[i],xx,y+r*h[i],p);
                }
            }
        };
        icon.setLayoutParams(new LinearLayout.LayoutParams(px(size),px(size)));
        icon.setImportantForAccessibility(View.IMPORTANT_FOR_ACCESSIBILITY_NO);return icon;
    }
    private TextView avatar(String name,long id,int size){
        String clean=name.trim();
        String initials=clean.isEmpty()?"?":new String(Character.toChars(clean.codePointAt(0))).toUpperCase(java.util.Locale.ROOT);
        int[] colors={0xff6255a6,0xff42628a,0xff8b4d70,0xff356a62,0xff775987};
        TextView v=label(initials,size<=38?15:20,WHITE,true);
        v.setGravity(Gravity.CENTER);v.setBackground(rounded(colors[(int)Math.floorMod(id,colors.length)],size/2));
        v.setLayoutParams(new LinearLayout.LayoutParams(px(size),px(size)));
        v.setImportantForAccessibility(View.IMPORTANT_FOR_ACCESSIBILITY_NO);return v;
    }
    private void section(LinearLayout where,String title){
        TextView text=label(title,12,MUTED,true);
        text.setLetterSpacing(.08f);add(where,text,20,false);
    }
    private static String roleName(String role){
        switch(role){case "admin":return "Администратор Takt";case "owner":return "Владелец";case "moderator":return "Модератор";default:return "Участник";}
    }
    private LinearLayout card(int surface){
        LinearLayout l=box(LinearLayout.VERTICAL);l.setBackground(shape(surface));padded(l,12,12);return l;
    }
    private LinearLayout box(int orientation) {
        LinearLayout l = new LinearLayout(this);
        l.setOrientation(orientation);
        l.setGravity(Gravity.CENTER_VERTICAL);
        return l;
    }
    private void add(LinearLayout parent, View child, int margin, boolean fill) {
        boolean row = parent.getOrientation() == LinearLayout.HORIZONTAL;
        LinearLayout.LayoutParams p = new LinearLayout.LayoutParams(
                row ? (fill ? 0 : -2) : -1, !row && fill ? 0 : -2, fill ? 1f : 0f);
        if (row) p.leftMargin = px(margin); else p.topMargin = px(margin);
        parent.addView(child, p);
    }
    private TextView label(String value, int size, int color, boolean bold) {
        TextView v = new TextView(this);
        v.setText(value);
        v.setTextColor(color);
        v.setTextSize(size);
        if (bold) v.setTypeface(Typeface.DEFAULT_BOLD);
        return v;
    }
    private Button button(String text, boolean primary, Runnable action) {
        Button b = new Button(this);
        b.setAllCaps(false);
        b.setText(text);
        b.setTextSize(15);
        b.setTextColor(new ColorStateList(new int[][]{new int[]{-android.R.attr.state_enabled},new int[0]},
                new int[]{MUTED,primary?INK:WHITE}));
        b.setMinHeight(px(48));b.setMinimumHeight(px(48));b.setMinWidth(px(48));b.setMinimumWidth(px(48));
        b.setStateListAnimator(null);
        buttonSurface(b,primary?ACCENT:SELECT,10);
        b.setPadding(px(12),px(8),px(12),px(8));
        if (action != null) b.setOnClickListener(v -> action.run());
        return b;
    }
    private EditText field(String hint, int type) {
        EditText e = new EditText(this);
        e.setSingleLine(true);
        e.setInputType(type);
        e.setSaveEnabled(false);
        e.setImportantForAutofill(View.IMPORTANT_FOR_AUTOFILL_NO);
        e.setHint(hint);
        e.setHintTextColor(MUTED);
        e.setTextColor(WHITE);
        e.setTextSize(16);
        e.setBackground(shape(SELECT));
        e.setMinimumHeight(px(50));
        e.setPadding(px(14),px(12),px(14),px(12));
        return e;
    }
    @Override protected void onCreate(Bundle state) {
        super.onCreate(state);
        preferenceStore=new VoicePreferenceStore(this);
        getWindow().addFlags(WindowManager.LayoutParams.FLAG_SECURE);
        root = box(LinearLayout.VERTICAL);
        root.setBackgroundColor(BG);
        root.setOnApplyWindowInsetsListener((v,i) -> {
            if (android.os.Build.VERSION.SDK_INT >= 35) {
                android.graphics.Insets bars = i.getInsets(android.view.WindowInsets.Type.systemBars()
                        | android.view.WindowInsets.Type.ime() | android.view.WindowInsets.Type.displayCutout());
                v.setPadding(bars.left,bars.top,bars.right,bars.bottom);
            } else v.setPadding(0,0,0,0);
            return i;
        });
        setContentView(root);
        login("");
    }
    private void screen(String title,String action,Runnable run) {screen(title,action,run,0,"");}
    private void screen(String title,String action,Runnable run,long shownVoice,String voiceName) {
        resetSocial();
        if(callNav.navigate(group,shownVoice,voiceName)) exitVoice();
        navigateVisual(group,shownVoice);
        dismissDialog();
        generation++;
        busy=sending=ready=blocked=false;
        lastId=failures=displayedMessages=0;
        draft.clear();main.removeCallbacks(poll);
        compose=null;messages=null;joinVoice=null;voiceRoster=null;currentRail=null;currentRailName=null;voiceRows.clear();
        root.removeAllViews();
        boolean catalog=group!=0 && channel==0 && shownVoice==0;
        LinearLayout top=box(LinearLayout.HORIZONTAL);
        top.setBackgroundColor(HEADER);padded(top,12,8);
        if(run!=null){
            Button back=button(action==null?"‹":action,false,run);
            back.setTextSize(13);padded(back,8,5);add(top,back,0,false);
        }else top.addView(mark(32));
        LinearLayout names=box(LinearLayout.VERTICAL);
        String eyebrow=group!=0 && !catalog?groupName:"TAKT";
        TextView brand=label(eyebrow,11,LAVENDER,true);
        brand.setSingleLine(true);brand.setEllipsize(android.text.TextUtils.TruncateAt.END);brand.setTooltipText(eyebrow);
        brand.setLetterSpacing(.05f);add(names,brand,0,false);
        TextView heading=label(title,20,WHITE,true);heading.setMaxLines(3);heading.setTooltipText(title);heading.setContentDescription(title);
        heading.setEllipsize(android.text.TextUtils.TruncateAt.END);add(names,heading,2,false);screenHeading=heading;
        add(top,names,10,true);
        if(group!=0){
            Button people=button("Люди",false,this::showMembers);people.setTextSize(13);padded(people,7,4);
            people.setContentDescription("Участники сообщества");add(top,people,5,false);
        }else if(api!=null && userId!=0 && run==null){
            Button settings=button("Профиль",false,this::showProfile);settings.setTextSize(13);add(top,settings,5,false);
        }
        add(root,top,0,false);
        addVoiceBar();addVisualBar();
        status=label("",13,ERROR,false);status.setAccessibilityLiveRegion(View.ACCESSIBILITY_LIVE_REGION_POLITE);
        padded(status,14,6);status.setVisibility(View.GONE);add(root,status,0,false);

        scroll=new ScrollView(this);
        scroll.setFillViewport(true);scroll.setClipToPadding(false);
        page=box(LinearLayout.VERTICAL);page.setGravity(Gravity.TOP);
        page.setBackgroundColor(channel!=0?CHAT:SIDE);page.setPadding(px(14),px(14),px(14),px(20));
        scroll.addView(page);
        if(catalog){
            LinearLayout body=box(LinearLayout.HORIZONTAL);
            body.setGravity(Gravity.TOP);
            ScrollView railScroll=makeRail();
            body.addView(railScroll,new LinearLayout.LayoutParams(px(58),-1));
            body.addView(scroll,new LinearLayout.LayoutParams(0,-1,1));
            add(root,body,0,true);
        }else add(root,scroll,0,true);
        paintVoice();paintVisual();
    }
    private ScrollView makeRail(){
        ScrollView sc=new ScrollView(this);sc.setBackgroundColor(RAIL);sc.setFillViewport(true);
        sc.setVerticalScrollBarEnabled(false);
        LinearLayout rail=box(LinearLayout.VERTICAL);rail.setGravity(Gravity.TOP|Gravity.CENTER_HORIZONTAL);padded(rail,5,8);
        Button servers=button("☰",false,this::home);servers.setContentDescription("Все сообщества");
        buttonSurface(servers,CARD,13);rail.addView(servers,new LinearLayout.LayoutParams(px(48),px(48)));
        Button friends=button("ЛС",false,this::showFriends);
        friends.setContentDescription("Друзья и личные сообщения");friends.setTextSize(13);padded(friends,1,1);
        rail.addView(friends,new LinearLayout.LayoutParams(px(48),px(48)));
        boolean current=false;
        for(int i=0;i<communities.length();i++){
            JSONObject item=communities.optJSONObject(i);if(item==null)continue;
            long id=item.optLong("id");String name=item.optString("name");
            if(id<=0 || name.isEmpty())continue;
            if(id==group)current=true;
            railItem(rail,id,name);
        }
        if(!current && group>0)railItem(rail,group,groupName);
        sc.addView(rail);return sc;
    }
    private void railItem(LinearLayout rail,long id,String name){
        String initials=name.isEmpty()?"?":new String(Character.toChars(name.codePointAt(0))).toUpperCase(java.util.Locale.ROOT);
        Button b=button(initials,id==group,()->channels(id,name));
        b.setContentDescription("Сообщество "+name+(id==group?", выбрано":""));b.setSelected(id==group);
        b.setTextSize(19);padded(b,0,0);buttonSurface(b,id==group?ACCENT:SELECT,14);
        TextView caption=label(name,10,id==group?LAVENDER:MUTED,id==group);
        caption.setGravity(Gravity.CENTER);caption.setMaxLines(2);caption.setEllipsize(android.text.TextUtils.TruncateAt.END);
        caption.setImportantForAccessibility(View.IMPORTANT_FOR_ACCESSIBILITY_NO);
        caption.setOnClickListener(v->channels(id,name));
        if(id==group){currentRail=b;currentRailName=caption;}
        LinearLayout.LayoutParams p=new LinearLayout.LayoutParams(px(48),px(48));p.topMargin=px(8);rail.addView(b,p);
        LinearLayout.LayoutParams cp=new LinearLayout.LayoutParams(-1,-2);cp.topMargin=px(2);rail.addView(caption,cp);
    }
    private void dismissDialog(){if(dialog!=null){dialog.dismiss();dialog=null;}}
    private AlertDialog showDialog(AlertDialog.Builder builder){
        dismissDialog();
        AlertDialog next=builder.create();dialog=next;
        if(next.getWindow()!=null)next.getWindow().addFlags(WindowManager.LayoutParams.FLAG_SECURE);
        next.setOnDismissListener(d->{if(dialog==next)dialog=null;});
        next.show();
        return next;
    }
    private void note(String text) {
        status.setText(text);
        status.setTextColor("Загрузка…".equals(text)?MUTED:ERROR);
        status.setVisibility(text.isEmpty() ? View.GONE : View.VISIBLE);
    }
    private void login(String reason) {
        exitVisual();exitVoice();saveSoundNow();soundScope="";sound=new VoiceSettings();
        String previous = api == null ? Protocol.DEFAULT_ORIGIN : api.origin;
        api = null;
        group = channel = userId = 0;
        username = "";communities=new JSONArray();
        screen("Вход",null,null);
        LinearLayout hero=card(CARD);hero.setGravity(Gravity.CENTER_HORIZONTAL);
        hero.addView(mark(70));
        add(hero,label("Твой круг. Твой Takt.",23,WHITE,true),14,false);
        add(hero,label("Общайтесь в чатах и голосовых каналах с друзьями.",14,MUTED,false),8,false);
        add(page,hero,12,false);
        EditText host = field("HTTPS-адрес сервера",InputType.TYPE_CLASS_TEXT | InputType.TYPE_TEXT_VARIATION_URI);
        host.setText(previous);
        host.setVisibility(previous.equals(Protocol.DEFAULT_ORIGIN) ? View.GONE : View.VISIBLE);
        add(page,host,8,false);
        EditText user = field("Имя пользователя",InputType.TYPE_CLASS_TEXT | InputType.TYPE_TEXT_FLAG_NO_SUGGESTIONS);
        EditText pass = field("Пароль",InputType.TYPE_CLASS_TEXT | InputType.TYPE_TEXT_VARIATION_PASSWORD);
        add(page,user,22,false);
        add(page,pass,10,false);
        add(page,label("Имя — 3–32 латинских буквы, цифры или _. Пароль — 15–128 символов.",14,MUTED,false),8,false);
        for (boolean register : new boolean[]{false,true}) {
            add(page,button(register ? "Зарегистрироваться" : "Войти",!register,() -> {
                if (busy) return;
                String name = user.getText().toString().trim();
                String password = pass.getText().toString();
                if (!name.matches("[A-Za-z0-9_]{3,32}") || password.codePointCount(0,password.length()) < 15
                        || password.codePointCount(0,password.length()) > 128) {
                    note("Проверьте имя и длину пароля."); return;
                }
                try { api = new Api(host.getVisibility() == View.VISIBLE ? host.getText().toString() : Protocol.DEFAULT_ORIGIN); }
                catch (IllegalArgumentException e) { note("Укажите HTTPS-адрес без пути и параметров."); return; }
                pass.setText("");
                host.setText(api.origin);
                host.setEnabled(false); user.setEnabled(false); pass.setEnabled(false);
                request(register ? "register" : "login",object("username",name,"password",password), result -> {
                    JSONObject actor = result.getJSONObject("user");
                    userId=actor.getLong("id");username=actor.getString("username");
                    soundScope=VoiceSettings.scope(api.origin,userId);
                    sound=preferenceStore.load(soundScope);soundDirty=false;
                    home();
                }, () -> {host.setEnabled(true); user.setEnabled(true); pass.setEnabled(true);});
            }),register ? 10 : 22,false);
        }
        Button change = button(previous.equals(Protocol.DEFAULT_ORIGIN) ? "Другой сервер" : "Сервер Takt",false,null);
        change.setOnClickListener(v -> {
            if (busy) return;
            boolean custom = host.getVisibility() != View.VISIBLE;
            pass.setText("");
            host.setText(Protocol.DEFAULT_ORIGIN);
            host.setVisibility(custom ? View.VISIBLE : View.GONE);
            change.setText(custom ? "Сервер Takt" : "Другой сервер");
            note(custom ? "Укажите HTTPS-адрес доверенного сервера." : "");
            if (custom) { host.requestFocus(); host.selectAll(); }
            else user.requestFocus();
            scroll.post(() -> scroll.scrollTo(0,0));
        });
        add(page,change,24,false);
        note(reason);
    }
    private void logout() {
        if (busy) { note("Дождитесь завершения запроса."); return; }
        showDialog(new AlertDialog.Builder(this).setTitle("Выйти из Takt?")
                .setMessage("При выходе локальные черновики удаляются. Если сервер недоступен, можно забыть сеанс только на телефоне.")
                .setPositiveButton("Выйти",(d,i)->{exitVoice();paintVoice();request("logout",object(),r->login(""),null);})
                .setNegativeButton("Отмена",null)
                .setNeutralButton("Забыть локально",(d,i)->login("Сеанс на сервере остаётся действительным.")));
    }
    // Social screens are separate from community membership. Leaving an active
    // call/share is explicit: never hide recording or remote-control state.
    private void socialEnter(Runnable next){
        if(api==null||userId==0)return;
        Runnable enter=()->{
            if(callNav.active()!=null||visual!=null||visualJoining||camera!=null){
                showDialog(new AlertDialog.Builder(this).setTitle("Выйти из звонка?")
                        .setMessage("Чтобы открыть друзей или профиль, завершится текущий звонок, показ экрана и управление. Вы сможете подключиться снова вручную.")
                        .setPositiveButton("Завершить и открыть",(d,i)->{exitVoice();exitVisual();next.run();})
                        .setNegativeButton("Остаться",null));
            }else next.run();
        };
        if(social==SocialPane.DM)leaveDm(enter);
        else if(channel!=0)leaveText(enter);
        else enter.run();
    }
    private void resetSocial(){
        main.removeCallbacks(dmPoll);main.removeCallbacks(visibleAvatars);
        for(AvatarTile tile:avatarTiles)releaseTile(tile);
        avatarTiles.clear();avatarTileLoading=false;
        social=SocialPane.NONE;socialBack=null;pickerEpoch=-1;
        avatarPreparing=false;dmCanSend=false;dmConflict=false;dmUnconfirmed=false;dmFailures=0;
        pendingAvatar=null;currentProfile=null;
        if(socialAvatar!=null)socialAvatar.removeAllViews();
        if(socialBitmap!=null)socialBitmap.recycle();
        socialBitmap=null;socialAvatar=null;avatarChoose=avatarClear=avatarSave=null;avatarInfo=null;socialDisplay=null;
        contactRows=conversationRows=lookupRows=dmRows=null;
        dmOlder=dmSend=null;dmPeer=0;dmUsername=null;dmWindow=null;
    }
    private void socialScreen(SocialPane pane,String title,Runnable back){
        group=channel=0;
        screen(title,"‹",back);
        social=pane;socialBack=back;
    }
    private interface SocialFailure {void accept(Exception error);}
    private void socialCall(String path,JSONObject data,boolean quiet,Result ok,SocialFailure failed){
        if(busy||api==null||userId==0||social==SocialPane.NONE)return;
        busy=true;int ticket=generation;Api conn=api;
        if(!quiet)note("Загрузка…");
        worker.execute(()->{
            try {
                JSONObject reply=conn.call(path,data);
                main.post(()->{
                    if(conn!=api||ticket!=generation)return;
                    busy=false;
                    if(!quiet)note("");
                    try{ok.accept(reply);}
                    catch(Exception error){if(ticket==generation){if(failed!=null)failed.accept(error);else note(socialProblem(error));}}
                    if(ticket==generation&&social==SocialPane.FRIENDS)main.post(visibleAvatars);
                });
            }catch(Exception error){
                main.post(()->{
                    if(sessionLost(conn,error)||conn!=api||ticket!=generation)return;
                    busy=false;
                    if(failed!=null)failed.accept(error);else note(socialProblem(error));
                });
            }
        });
    }
    private String socialProblem(Exception error){
        Api.Failure f=error instanceof Api.Failure?(Api.Failure)error:null;
        if(f==null)return "Не удалось получить ответ. Повторите попытку.";
        if(f.status==429)return "Слишком много запросов. Попробуйте позже.";
        if("dm_full".equals(f.code))return "Достигнут лимит личных сообщений. Старая переписка сохранена.";
        if(f.status==409)return "Состояние изменилось или достигнут лимит. Обновите список.";
        if(f.status==404)return "Объект недоступен или сервер ещё не поддерживает эту функцию.";
        if(f.status==403)return "Это действие сейчас недоступно.";
        if(f.status==400||f.status==413)return "Проверьте введённые данные и размер изображения.";
        return "Сервер недоступен. Повторите попытку.";
    }
    private void showProfile(){socialEnter(()->ownProfile(this::home));}
    private FrameLayout avatarFrame(String name,long id){return avatarFrame(name,id,84);}
    private FrameLayout avatarFrame(String name,long id,int size){
        FrameLayout frame=new FrameLayout(this);
        frame.setLayoutParams(new LinearLayout.LayoutParams(px(size),px(size)));
        frame.setBackground(rounded(CARD,size/2));frame.setClipToOutline(true);
        View initial=avatar(name,id,size);frame.addView(initial,new FrameLayout.LayoutParams(-1,-1));
        frame.setImportantForAccessibility(View.IMPORTANT_FOR_ACCESSIBILITY_NO);
        return frame;
    }
    private void paintAvatar(byte[] bytes){
        if(socialAvatar==null||currentProfile==null)return;
        socialAvatar.removeAllViews();
        if(socialBitmap!=null){socialBitmap.recycle();socialBitmap=null;}
        if(bytes!=null){
            try{socialBitmap=AvatarPicker.bitmap(bytes);}catch(RuntimeException ignored){}
        }
        if(socialBitmap==null){
            socialAvatar.addView(avatar(currentProfile.displayName,currentProfile.id,84),new FrameLayout.LayoutParams(-1,-1));
        }else{
            ImageView image=new ImageView(this);image.setScaleType(ImageView.ScaleType.CENTER_CROP);image.setImageBitmap(socialBitmap);
            socialAvatar.addView(image,new FrameLayout.LayoutParams(-1,-1));
        }
    }
    private void loadAvatar(SocialData.Profile profile){
        if(!profile.avatar)return;
        int epoch=generation;Api conn=api;
        worker.execute(()->{
            try{
                byte[] bytes=conn.avatar(profile.id);
                main.post(()->{
                    if(conn==api&&epoch==generation&&currentProfile!=null&&currentProfile.id==profile.id&&
                            currentProfile.version==profile.version&&pendingAvatar==null&&!avatarPreparing)paintAvatar(bytes);
                });
            }catch(Exception e){main.post(()->sessionLost(conn,e));}
        });
    }
    private void releaseTile(AvatarTile tile){
        if(tile.bitmap==null)return;
        tile.host.removeAllViews();
        tile.bitmap.recycle();tile.bitmap=null;
        tile.host.addView(avatar(tile.profile.displayName,tile.profile.id,42),new FrameLayout.LayoutParams(-1,-1));
    }
    private boolean tileVisible(AvatarTile tile){
        return tile.host.isAttachedToWindow()&&tile.host.getGlobalVisibleRect(new android.graphics.Rect());
    }
    private void loadVisibleAvatars(){
        if(social!=SocialPane.FRIENDS||!visible||busy||avatarTileLoading)return;
        AvatarTile choose=null;int loaded=0;
        for(AvatarTile tile:avatarTiles){
            if(!tileVisible(tile)){releaseTile(tile);continue;}
            if(tile.bitmap!=null)loaded++;
            else if(choose==null&&!tile.failed)choose=tile;
        }
        if(choose==null||loaded>=12)return;
        final AvatarTile tile=choose;final int epoch=generation;final Api conn=api;
        avatarTileLoading=true;
        worker.execute(()->{
            try{
                byte[] bytes=conn.avatar(tile.profile.id);
                main.post(()->{
                    if(epoch!=generation||conn!=api)return;
                    avatarTileLoading=false;
                    if(tileVisible(tile)){
                        try{tile.bitmap=AvatarPicker.bitmap(bytes);}catch(RuntimeException ignored){}
                        if(tile.bitmap!=null){
                            tile.host.removeAllViews();ImageView image=new ImageView(this);
                            image.setScaleType(ImageView.ScaleType.CENTER_CROP);image.setImageBitmap(tile.bitmap);
                            tile.host.addView(image,new FrameLayout.LayoutParams(-1,-1));
                        }else tile.failed=true;
                    }
                    main.post(visibleAvatars);
                });
            }catch(Exception e){main.post(()->{
                if(sessionLost(conn,e)||epoch!=generation||conn!=api)return;
                avatarTileLoading=false;tile.failed=true;main.post(visibleAvatars);
            });}
        });
    }
    private LinearLayout socialIdentity(String name,long id,String handle){
        LinearLayout row=box(LinearLayout.HORIZONTAL);
        socialAvatar=avatarFrame(name,id);row.addView(socialAvatar);
        LinearLayout labels=box(LinearLayout.VERTICAL);
        socialDisplay=label(name,22,WHITE,true);add(labels,socialDisplay,0,false);add(labels,label("@"+handle,14,LAVENDER,false),5,false);
        add(row,labels,12,true);return row;
    }
    private void ownProfile(Runnable back){
        socialScreen(SocialPane.OWN,"Мой профиль",back);
        LinearLayout profileCard=card(CARD);add(profileCard,socialIdentity(username,userId,username),0,false);
        EditText display=field("Отображаемое имя",InputType.TYPE_CLASS_TEXT|InputType.TYPE_TEXT_FLAG_CAP_WORDS);
        EditText about=field("О себе",InputType.TYPE_CLASS_TEXT|InputType.TYPE_TEXT_FLAG_CAP_SENTENCES);
        add(profileCard,label("Имя до 64 символов. Пустое поле — имя аккаунта.",13,MUTED,false),12,false);
        add(profileCard,display,5,false);add(profileCard,label("О себе · до 160 символов",13,MUTED,false),10,false);add(profileCard,about,5,false);
        Button save=button("Сохранить профиль",true,()->{
            if(busy||currentProfile==null)return;
            String name=display.getText().toString(),bio=about.getText().toString();
            if(!SocialData.validProfileText(name,64)||!SocialData.validProfileText(bio,160)){
                note("Имя до 64, описание до 160 символов, без переноса строки.");return;
            }
            socialCall("action",object("action","profile.update","displayName",name,"about",bio),false,r->{
                SocialData.Profile fresh=SocialData.profile(r,userId);
                // Identity is stable and only own display fields change.
                if(!fresh.username.equals(username))throw new java.io.IOException("profile");
                currentProfile=fresh;socialDisplay.setText(fresh.displayName);display.setText(fresh.displayName);about.setText(fresh.about);
                note("Профиль сохранён.");
            },null);
        });
        add(profileCard,save,12,false);add(page,profileCard,0,false);
        LinearLayout images=card(CARD);section(images,"Аватар");avatarInfo=label("Квадратное фото 128 × 128. Отправляется только после сохранения.",13,MUTED,false);
        add(images,avatarInfo,4,false);
        avatarChoose=button("Выбрать изображение",false,this::pickAvatar);avatarSave=button("Сохранить аватар",true,()->uploadAvatar(false));
        avatarClear=button("Удалить аватар",false,()->showDialog(new AlertDialog.Builder(this).setTitle("Удалить аватар?")
                .setPositiveButton("Удалить",(d,i)->uploadAvatar(true)).setNegativeButton("Отмена",null)));
        add(images,avatarChoose,8,false);add(images,avatarSave,5,false);add(images,avatarClear,5,false);add(page,images,12,false);
        display.setEnabled(false);about.setEnabled(false);save.setEnabled(false);refreshAvatarButtons();
        add(page,button("Настройки звука",false,this::showAudioSettings),16,false);
        add(page,label("Сервис аккаунтов: "+api.origin,13,MUTED,false),8,false);
        add(page,button("Выйти из аккаунта",false,this::logout),10,false);
        socialCall("profile",null,false,r->{
            SocialData.Profile fresh=SocialData.profile(r,userId);
            if(!fresh.username.equals(username))throw new java.io.IOException("profile");
            currentProfile=fresh;socialDisplay.setText(fresh.displayName);display.setText(fresh.displayName);about.setText(fresh.about);
            display.setEnabled(true);about.setEnabled(true);save.setEnabled(true);
            paintAvatar(null);refreshAvatarButtons();loadAvatar(fresh);
        },e->note(socialProblem(e)));
    }
    private void refreshAvatarButtons(){
        if(avatarChoose==null)return;
        boolean allowed=currentProfile!=null&&!avatarPreparing&&!busy;
        avatarChoose.setEnabled(allowed);avatarSave.setEnabled(allowed&&pendingAvatar!=null);
        avatarClear.setEnabled(allowed&&currentProfile.avatar);
        avatarInfo.setText(avatarPreparing?"Подготовка безопасной копии…":pendingAvatar!=null?
                "Предпросмотр. Нажмите «Сохранить аватар», чтобы отправить.":"Фото 128 × 128, без исходных метаданных.");
    }
    private void pickAvatar(){
        if(social!=SocialPane.OWN||busy||avatarPreparing||currentProfile==null)return;
        pickerEpoch=generation;
        android.content.Intent choose=new android.content.Intent(android.content.Intent.ACTION_OPEN_DOCUMENT);
        choose.addCategory(android.content.Intent.CATEGORY_OPENABLE);choose.setType("image/*");
        choose.addFlags(android.content.Intent.FLAG_GRANT_READ_URI_PERMISSION);
        try{startActivityForResult(choose,AVATAR_RESULT);}catch(android.content.ActivityNotFoundException e){pickerEpoch=-1;note("Системный выбор изображения недоступен.");}
    }
    private void avatarResult(int result,android.content.Intent data){
        int epoch=pickerEpoch;pickerEpoch=-1;
        if(epoch!=generation||social!=SocialPane.OWN||currentProfile==null||result!=RESULT_OK||data==null)return;
        android.net.Uri uri=data.getData();
        if(uri==null||!"content".equals(uri.getScheme())){note("Выберите локальное изображение.");return;}
        avatarPreparing=true;refreshAvatarButtons();
        worker.execute(()->{
            try{
                byte[] jpeg=AvatarPicker.prepare(getContentResolver(),uri);
                main.post(()->{
                    if(epoch!=generation||social!=SocialPane.OWN)return;
                    avatarPreparing=false;pendingAvatar=jpeg;paintAvatar(jpeg);refreshAvatarButtons();note("");
                });
            }catch(Exception e){main.post(()->{
                if(epoch!=generation||social!=SocialPane.OWN)return;
                avatarPreparing=false;refreshAvatarButtons();note("Не удалось открыть изображение. Выберите фото до 8 МБ.");
            });}
        });
    }
    private void uploadAvatar(boolean clear){
        if(currentProfile==null||busy||avatarPreparing||!clear&&pendingAvatar==null)return;
        byte[] image=clear?null:pendingAvatar;
        socialCall("profile/avatar",object("jpeg",clear?JSONObject.NULL:AvatarImage.base64(image)),false,r->{
            SocialData.Profile fresh=SocialData.profile(r,userId);
            if(!fresh.username.equals(username)||fresh.avatar==clear)throw new java.io.IOException("avatar");
            currentProfile=fresh;pendingAvatar=null;paintAvatar(image);refreshAvatarButtons();note(clear?"Аватар удалён.":"Аватар сохранён.");
        },e->{refreshAvatarButtons();note(socialProblem(e));});
        refreshAvatarButtons();
    }
    private void showFriends(){socialEnter(this::friendsPane);}
    private void friendsPane(){friendsPane(false);}
    private void friendsPane(boolean messagesTab){
        socialScreen(SocialPane.FRIENDS,"Друзья и сообщения",this::home);
        friendMessagesTab=messagesTab;
        LinearLayout options=box(LinearLayout.HORIZONTAL);
        add(options,button("Мой профиль",false,()->{boolean backTab=friendMessagesTab;ownProfile(()->friendsPane(backTab));}),0,true);
        add(options,button("Обновить",false,()->{if(!busy)friendsPane(friendMessagesTab);}),6,true);add(page,options,0,false);
        LinearLayout tabs=box(LinearLayout.HORIZONTAL);
        Button friendsTab=button("Друзья",false,null),dmTab=button("Сообщения",false,null);
        add(tabs,friendsTab,0,true);add(tabs,dmTab,6,true);add(page,tabs,9,false);
        LinearLayout friendsArea=box(LinearLayout.VERTICAL),dmArea=box(LinearLayout.VERTICAL);
        add(page,friendsArea,10,false);add(page,dmArea,10,false);
        Runnable showTabs=()->{
            friendsArea.setVisibility(friendMessagesTab?View.GONE:View.VISIBLE);
            dmArea.setVisibility(friendMessagesTab?View.VISIBLE:View.GONE);
            friendsTab.setSelected(!friendMessagesTab);dmTab.setSelected(friendMessagesTab);
            buttonSurface(friendsTab,friendMessagesTab?SELECT:ACCENT,10);
            buttonSurface(dmTab,friendMessagesTab?ACCENT:SELECT,10);
            friendsTab.setTextColor(friendMessagesTab?WHITE:INK);dmTab.setTextColor(friendMessagesTab?INK:WHITE);
            scroll.scrollTo(0,0);main.removeCallbacks(visibleAvatars);main.post(visibleAvatars);
        };
        friendsTab.setContentDescription("Друзья и запросы");dmTab.setContentDescription("Личные сообщения");
        friendsTab.setOnClickListener(v->{friendMessagesTab=false;showTabs.run();});
        dmTab.setOnClickListener(v->{friendMessagesTab=true;showTabs.run();});
        scroll.setOnScrollChangeListener((v,x,y,oldX,oldY)->{main.removeCallbacks(visibleAvatars);main.postDelayed(visibleAvatars,160);});
        LinearLayout intro=card(CARD);
        add(intro,label("Связь с близкими",20,WHITE,true),0,false);
        add(intro,label("Добавьте друга по точному @имени. Личные сообщения доступны после принятия запроса.",14,MUTED,false),6,false);
        EditText exact=field("@username",InputType.TYPE_CLASS_TEXT|InputType.TYPE_TEXT_FLAG_NO_SUGGESTIONS);
        exact.setMaxLines(1);add(intro,exact,12,false);
        add(intro,button("Найти",true,()->{
            if(busy)return;
            String name=exact.getText().toString().trim();if(name.startsWith("@"))name=name.substring(1);
            if(!SocialData.username(name)){note("Введите точное имя: 3–32 латинских буквы, цифры или _.");return;}
            final String query=name;lookupRows.removeAllViews();
            hideCatalogKeyboard(exact);
            socialCall("contacts/lookup",object("username",query),false,r->{
                lookupRows.removeAllViews();add(lookupRows,contactCard(SocialData.lookup(r,query,userId)),0,false);
            },e->{lookupRows.removeAllViews();note(socialProblem(e));});
        }),8,false);
        lookupRows=box(LinearLayout.VERTICAL);add(intro,lookupRows,10,false);
        add(friendsArea,intro,0,false);
        section(friendsArea,"ДРУЗЬЯ И ЗАПРОСЫ");
        contactRows=box(LinearLayout.VERTICAL);add(friendsArea,contactRows,0,false);
        add(contactRows,label("Загрузка…",14,MUTED,false),10,false);
        section(dmArea,"ЛИЧНЫЕ СООБЩЕНИЯ");
        conversationRows=box(LinearLayout.VERTICAL);add(dmArea,conversationRows,0,false);
        add(conversationRows,label("Загрузка…",14,MUTED,false),10,false);
        add(dmArea,label("Личные сообщения: TLS, история доступна серверу. Нет сквозного шифрования или отметок о прочтении.",12,MUTED,false),16,false);
        showTabs.run();
        socialCall("contacts",null,false,r->{
            renderContacts(SocialData.contacts(r,userId));loadConversations();
        },e->{
            contactRows.removeAllViews();add(contactRows,label("Список недоступен. Нажмите «Обновить».",14,MUTED,false),8,false);
            loadConversations();
        });
    }
    private void renderContacts(java.util.List<SocialData.Contact> contacts){
        contactRows.removeAllViews();
        if(contacts.isEmpty()){add(contactRows,label("Пока нет друзей или запросов.",14,MUTED,false),10,false);return;}
        String[] states={"friend","incoming","outgoing","blocked"};
        String[] titles={"Друзья","Входящие запросы","Отправленные запросы","Заблокированные"};
        for(int i=0;i<states.length;i++){
            boolean header=false;for(SocialData.Contact c:contacts){
                if(!c.relation.equals(states[i]))continue;
                if(!header){section(contactRows,titles[i]);header=true;}
                add(contactRows,contactCard(c),8,false);
            }
        }
    }
    private void loadConversations(){
        socialCall("dms",null,false,r->{
            java.util.List<SocialData.Conversation> rows=SocialData.conversations(r,userId);
            conversationRows.removeAllViews();
            if(rows.isEmpty())add(conversationRows,label("Нет переписок. Начните с добавления друга.",14,MUTED,false),8,false);
            for(SocialData.Conversation c:rows){
                if(!c.canSend&&!c.hasMessages)continue;
                LinearLayout item=card(CARD);
                add(item,memberRow(c.username,c.id,c.canSend?"Личные сообщения":"История · только чтение",false),0,false);
                add(item,button("Открыть переписку",c.canSend,()->openDm(c.id,c.username)),6,false);
                add(conversationRows,item,8,false);
            }
            scroll.post(visibleAvatars);
        },e->{
            conversationRows.removeAllViews();add(conversationRows,label("Переписки недоступны.",14,MUTED,false),8,false);note(socialProblem(e));
        });
    }
    private LinearLayout contactCard(SocialData.Contact c){
        LinearLayout card=card(CARD);
        LinearLayout identity=box(LinearLayout.HORIZONTAL);
        if(c.profile!=null&&c.profile.avatar&&c.relation.equals("friend")){
            FrameLayout frame=avatarFrame(c.name(),c.id,42);identity.addView(frame);
            avatarTiles.add(new AvatarTile(c.profile,frame));
        }else identity.addView(avatar(c.name(),c.id,42));
        LinearLayout names=box(LinearLayout.VERTICAL);
        add(names,label(c.name(),16,WHITE,true),0,false);
        add(names,label("@"+c.username,13,LAVENDER,false),4,false);add(identity,names,10,true);add(card,identity,0,false);
        switch(c.relation){
            case "friend":
                add(card,button("Написать",true,()->openDm(c.id,c.username)),10,false);
                add(card,button("Профиль",false,()->personPane(c)),5,false);
                add(card,button("Удалить из друзей",false,()->confirmContact(c,"remove")),5,false);break;
            case "incoming":
                add(card,button("Принять запрос",true,()->contactAction(c,"accept")),8,false);
                add(card,button("Отклонить",false,()->contactAction(c,"decline")),5,false);break;
            case "outgoing":
                add(card,label("Запрос отправлен, ждём подтверждения.",13,MUTED,false),6,false);
                add(card,button("Отменить запрос",false,()->contactAction(c,"cancel")),6,false);break;
            case "blocked":
                add(card,button("Разблокировать",false,()->contactAction(c,"unblock")),8,false);break;
            default:
                add(card,button("Отправить запрос в друзья",true,()->contactAction(c,"request")),8,false);
        }
        if(!c.relation.equals("blocked"))add(card,button("Заблокировать",false,()->confirmContact(c,"block")),5,false);
        return card;
    }
    private void confirmContact(SocialData.Contact c,String action){
        if(busy)return;
        showDialog(new AlertDialog.Builder(this)
                .setTitle((action.equals("block")?"Заблокировать @":"Удалить из друзей @")+c.username+"?")
                .setMessage("Новые личные сообщения будут недоступны. Существующая переписка останется только для чтения.")
                .setPositiveButton(action.equals("block")?"Заблокировать":"Удалить",(d,i)->contactAction(c,action))
                .setNegativeButton("Отмена",null));
    }
    private void contactAction(SocialData.Contact c,String action){
        if(busy)return;
        JSONObject body=(action.equals("request")||action.equals("block"))?
                object("action","contact."+action,"username",c.username):object("action","contact."+action,"userId",c.id);
        socialCall("action",body,false,r->{
            if(!SocialData.bool(r,"ok"))throw new java.io.IOException("contact");
            friendsPane();
        },e->note(socialProblem(e)));
    }
    private void personPane(SocialData.Contact c){
        if(!c.relation.equals("friend"))return;
        socialScreen(SocialPane.PERSON,"Профиль",this::friendsPane);
        socialCall("profiles/"+c.id,null,false,r->{
            SocialData.Profile p=SocialData.profile(r,c.id);
            if(!p.username.equals(c.username))throw new java.io.IOException("profile");
            currentProfile=p;
            LinearLayout card=card(CARD);add(card,socialIdentity(p.displayName,p.id,p.username),0,false);
            if(!p.about.isEmpty())add(card,label(p.about,15,WHITE,false),14,false);
            add(card,button("Личное сообщение",true,()->openDm(p.id,p.username)),16,false);add(page,card,0,false);loadAvatar(p);
        },e->note(socialProblem(e)));
    }
    private void openDm(long peer,String handle){
        if(peer==userId||peer<=0||peer>VoiceWire.MAX_ID||!SocialData.username(handle))return;
        socialScreen(SocialPane.DM,"@"+handle,()->leaveDm(()->friendsPane(true)));
        dmPeer=peer;dmUsername=handle;dmWindow=new SocialData.Window();
        LinearLayout header=card(CARD);add(header,memberRow(handle,peer,"Личная переписка",false),0,false);
        add(header,label("TLS · история хранится на сервере",12,MUTED,false),6,false);add(page,header,0,false);
        dmOlder=button("Загрузить предыдущие сообщения",false,()->{
            if(dmWindow!=null&&dmWindow.more&&dmWindow.first()>0)dmHistory(dmWindow.first());
        });dmOlder.setVisibility(View.GONE);add(page,dmOlder,8,false);
        dmRows=box(LinearLayout.VERTICAL);add(page,dmRows,8,false);
        LinearLayout row=box(LinearLayout.HORIZONTAL);row.setBackground(shape(SELECT));padded(row,7,5);
        compose=field("Личное сообщение",InputType.TYPE_CLASS_TEXT|InputType.TYPE_TEXT_FLAG_MULTI_LINE|InputType.TYPE_TEXT_FLAG_NO_SUGGESTIONS);
        compose.setSingleLine(false);compose.setMaxLines(4);compose.setEnabled(false);
        dmSend=button("Отправить",true,this::dmPost);dmSend.setEnabled(false);
        compose.addTextChangedListener(new android.text.TextWatcher(){
            public void beforeTextChanged(CharSequence s,int start,int count,int after){}
            public void onTextChanged(CharSequence s,int start,int before,int count){}
            public void afterTextChanged(android.text.Editable s){
                if(!sending&&!draft.matches(s.toString())){dmConflict=false;dmUnconfirmed=false;}
                paintDmControls();
            }
        });
        add(row,compose,0,true);add(row,dmSend,6,false);panel(root,row,9,3,false);
        dmHistory(0);
    }
    private void paintDmControls(){
        if(social!=SocialPane.DM||dmSend==null||dmOlder==null||dmWindow==null||compose==null)return;
        compose.setEnabled(dmCanSend&&!sending);
        compose.setHint(dmCanSend?"Личное сообщение":"Только чтение");
        dmSend.setText(sending?"Отправка…":"Отправить");
        dmSend.setEnabled(dmCanSend&&!sending&&!busy&&!dmConflict&&Protocol.validText(compose.getText().toString().replace("\r\n","\n")));
        dmOlder.setVisibility(dmWindow.more?View.VISIBLE:View.GONE);dmOlder.setEnabled(!busy&&!sending);
    }
    private void dmSchedule(){
        main.removeCallbacks(dmPoll);
        if(social==SocialPane.DM&&visible&&!busy&&!sending)main.postDelayed(dmPoll,Math.min(60000,5000L<<Math.min(4,dmFailures)));
    }
    private void dmHistory(long before){
        if(social!=SocialPane.DM||!visible||busy||sending||dmWindow==null)return;
        main.removeCallbacks(dmPoll);
        long peer=dmPeer;int position=scroll.getScrollY(),height=page.getHeight();
        boolean bottom=height<=position+scroll.getHeight()+px(80);
        socialCall(SocialData.path(peer,before),null,before==0&&dmWindow.initialized,r->{
            SocialData.History h=new SocialData.History(r,userId,peer,before);
            boolean first=!dmWindow.initialized;
            boolean changed=dmWindow.add(h,before>0);
            dmCanSend=dmWindow.canSend;dmFailures=0;
            if(changed){
                renderDm();
                ScrollView current=scroll;LinearLayout currentPage=page;
                current.post(()->{
                    if(current!=scroll||social!=SocialPane.DM)return;
                    if(before>0)current.scrollTo(0,position+Math.max(0,currentPage.getHeight()-height));
                    else if(first||bottom)current.fullScroll(View.FOCUS_DOWN);
                });
            }
            if(!dmCanSend)note("История доступна только для чтения. Отправлять сообщения могут только друзья.");
            else if(!dmConflict&&!dmUnconfirmed)note("");
            paintDmControls();dmSchedule();
        },e->{
            if(e instanceof Api.Failure&&(((Api.Failure)e).status==403||((Api.Failure)e).status==404)){
                friendsPane(true);note("Эта переписка больше недоступна.");return;
            }
            dmCanSend=false;dmFailures=Math.min(4,dmFailures+1);
            note(socialProblem(e));paintDmControls();dmSchedule();
        });
        paintDmControls();
    }
    private void renderDm(){
        dmRows.removeAllViews();
        if(dmWindow.rows.isEmpty()){
            add(dmRows,label("Пока нет сообщений",17,MUTED,true),16,false);return;
        }
        for(SocialData.Message m:dmWindow.rows.values()){
            LinearLayout bubble=card(m.sender==userId?SELECT:CARD);
            String when=DateFormat.getDateTimeInstance(DateFormat.SHORT,DateFormat.SHORT).format(new Date(m.created*1000L));
            TextView by=label("@"+m.username+"  ·  "+when,12,LAVENDER,true);add(bubble,by,0,false);
            TextView text=label(m.text,16,WHITE,false);text.setTextIsSelectable(true);add(bubble,text,6,false);
            add(dmRows,bubble,8,false);
        }
    }
    private void dmPost(){
        if(social!=SocialPane.DM||busy||sending||!dmCanSend||dmConflict)return;
        String text=compose.getText().toString().replace("\r\n","\n");
        if(!Protocol.validText(text)){note("Введите сообщение от 1 до 500 символов.");return;}
        main.removeCallbacks(dmPoll);sending=true;paintDmControls();long peer=dmPeer;
        socialCall("action",object("action","dm.send","userId",peer,"text",text,"clientNonce",draft.nonceFor(text)),false,r->{
            SocialData.sent(r,userId,peer,text);
            sending=false;draft.clear();compose.setText("");dmConflict=false;dmUnconfirmed=false;paintDmControls();dmHistory(0);
        },e->{
            sending=false;Api.Failure f=e instanceof Api.Failure?(Api.Failure)e:null;
            dmConflict=f!=null&&f.status==409;dmUnconfirmed=!dmConflict;
            if(f!=null&&(f.status==403||f.status==404)){dmCanSend=false;paintDmControls();dmHistory(0);return;}
            note(dmConflict?socialProblem(e):"Отправка не подтверждена. Повторите с тем же текстом, чтобы не создать дубликат.");
            paintDmControls();dmSchedule();
        });
    }
    private void leaveDm(Runnable next){
        if(sending){note("Дождитесь подтверждения отправки.");return;}
        if(compose!=null&&compose.length()>0){
            int epoch=generation;showDialog(new AlertDialog.Builder(this).setMessage("Выйти из переписки и убрать черновик?")
                    .setPositiveButton("Выйти",(d,i)->{if(epoch==generation)next.run();}).setNegativeButton("Остаться",null));
        }else next.run();
    }

    private static final class CatalogPane {
        final EditText input;final Button clear;final TextView counts;final LinearLayout rows;
        CatalogPane(EditText input,Button clear,TextView counts,LinearLayout rows){
            this.input=input;this.clear=clear;this.counts=counts;this.rows=rows;
        }
    }
    private CatalogPane catalogPane(String hint){
        LinearLayout search=box(LinearLayout.HORIZONTAL);
        EditText input=field(hint,InputType.TYPE_CLASS_TEXT|InputType.TYPE_TEXT_FLAG_NO_SUGGESTIONS);
        input.setFilters(new android.text.InputFilter[]{new android.text.InputFilter.LengthFilter(128)});
        input.setImeOptions(android.view.inputmethod.EditorInfo.IME_ACTION_SEARCH|android.view.inputmethod.EditorInfo.IME_FLAG_NO_PERSONALIZED_LEARNING);
        input.setContentDescription(hint);input.setEnabled(false);add(search,input,0,true);
        Button clear=button("×",false,()->input.setText(""));clear.setTextSize(22);
        clear.setContentDescription("Очистить поиск");clear.setEnabled(false);add(search,clear,5,false);
        add(page,search,8,false);
        TextView counts=label("Загрузка списка…",12,MUTED,false);
        counts.setAccessibilityLiveRegion(View.ACCESSIBILITY_LIVE_REGION_POLITE);add(page,counts,8,false);
        LinearLayout rows=box(LinearLayout.VERTICAL);add(page,rows,4,false);
        input.setOnEditorActionListener((v,action,event)->{
            if(action==android.view.inputmethod.EditorInfo.IME_ACTION_SEARCH){hideCatalogKeyboard(input);return true;}
            return false;
        });
        return new CatalogPane(input,clear,counts,rows);
    }
    private void hideCatalogKeyboard(EditText input){
        android.view.inputmethod.InputMethodManager ime=getSystemService(android.view.inputmethod.InputMethodManager.class);
        if(ime!=null)ime.hideSoftInputFromWindow(input.getWindowToken(),0);input.clearFocus();
    }
    private void openCatalogEntry(RoomCatalog.Entry entry,EditText search){
        RoomCatalog.Destination target=entry.destination();if(target==RoomCatalog.Destination.NONE)return;
        hideCatalogKeyboard(search);
        switch(target){
            case COMMUNITY:channels(entry.id,entry.name);break;
            case TEXT:chat(entry.id,entry.name);break;
            case VOICE_VIEW:voiceRoom(entry.id,entry.name);break; // explicit join is on the room pane
            default:break;
        }
    }
    private void bindCatalog(CatalogPane pane,java.util.List<RoomCatalog.Entry> authorized,boolean rooms){
        final int scene=generation;
        final java.util.List<RoomCatalog.Entry> entries=java.util.Collections.unmodifiableList(new java.util.ArrayList<>(authorized));
        Runnable render=()->{
            if(scene!=generation)return;
            String query=pane.input.getText().toString();
            java.util.List<RoomCatalog.Entry> shown=RoomCatalog.filter(entries,query);
            boolean searching=!RoomCatalog.normalize(query).isEmpty();
            pane.clear.setEnabled(pane.input.length()>0);
            pane.counts.setText("Показано "+shown.size()+" из "+entries.size());
            pane.rows.removeAllViews();
            if(rooms)voiceRows.clear();
            if(shown.isEmpty()){
                String text=searching?"Ничего не найдено. Измените название или очистите поиск.":
                    rooms?"В этом сообществе пока нет комнат.":"Здесь появятся сообщества. Создайте первое или вступите по приглашению.";
                add(pane.rows,label(text,14,MUTED,false),10,false);
            }else if(rooms){
                for(String kind:new String[]{"text","voice"}){
                    int count=0;for(RoomCatalog.Entry e:shown)if(kind.equals(e.kind))count++;
                    if(count==0&&searching)continue;
                    section(pane.rows,(kind.equals("text")?"ТЕКСТОВЫЕ КОМНАТЫ":"ГОЛОСОВЫЕ КОМНАТЫ")+" · "+count);
                    if(count==0)add(pane.rows,label("Пока нет комнат этого типа",13,MUTED,false),6,false);
                    for(RoomCatalog.Entry e:shown){
                        if(!kind.equals(e.kind))continue;
                        String type=e.voice()?"Голосовая комната":"Текстовый чат";
                        String primary=(e.voice()?"◖  ":"#  ")+e.name;
                        android.text.SpannableString name=new android.text.SpannableString(primary+"\n"+type);
                        name.setSpan(new android.text.style.RelativeSizeSpan(.80f),primary.length()+1,name.length(),android.text.Spanned.SPAN_EXCLUSIVE_EXCLUSIVE);
                        name.setSpan(new android.text.style.ForegroundColorSpan(MUTED),primary.length()+1,name.length(),android.text.Spanned.SPAN_EXCLUSIVE_EXCLUSIVE);
                        Button row=button("",false,()->openCatalogEntry(e,pane.input));row.setText(name);
                        row.setGravity(Gravity.START|Gravity.CENTER_VERTICAL);row.setSingleLine(false);row.setMinHeight(px(64));row.setMinimumHeight(px(64));
                        row.setEnabled(e.openable);row.setContentDescription(type+": "+e.name+(e.openable?"":", недоступно"));
                        row.setTooltipText(e.name);buttonSurface(row,CARD,10);
                        if(e.voice())voiceRows.put(e.id,row);
                        add(pane.rows,row,6,false);
                    }
                }
            }else for(RoomCatalog.Entry e:shown){
                LinearLayout row=box(LinearLayout.HORIZONTAL);row.setBackground(new RippleDrawable(ColorStateList.valueOf(0x26ffffff),shape(CARD),null));
                padded(row,12,10);row.setMinimumHeight(px(66));row.addView(avatar(e.name,e.id,44));
                LinearLayout details=box(LinearLayout.VERTICAL);
                add(details,label(e.name,17,WHITE,true),0,false);add(details,label(roleName(e.role),12,MUTED,false),4,false);
                add(row,details,12,true);add(row,label("›",20,LAVENDER,true),6,false);
                row.setFocusable(true);row.setTooltipText(e.name);row.setContentDescription(e.name+", "+roleName(e.role));
                row.setOnClickListener(v->openCatalogEntry(e,pane.input));add(pane.rows,row,8,false);
            }
            if(rooms)paintVoice(); // selection styling only, never join/leave on a keystroke
        };
        pane.input.setEnabled(true);
        pane.input.addTextChangedListener(new android.text.TextWatcher(){
            public void beforeTextChanged(CharSequence s,int start,int count,int after){}
            public void onTextChanged(CharSequence s,int start,int before,int count){}
            public void afterTextChanged(android.text.Editable s){render.run();}
        });
        render.run();
    }
    private void home() {
        channel=group=0;
        screen("Сообщества",null,null);
        LinearLayout intro=card(CARD);
        LinearLayout identity=box(LinearLayout.HORIZONTAL);identity.addView(avatar(username,userId,42));
        LinearLayout who=box(LinearLayout.VERTICAL);
        add(who,label("@"+username,16,WHITE,true),0,false);
        add(who,label("Ваши сообщества",13,MUTED,false),3,false);
        add(identity,who,10,true);add(intro,identity,0,false);
        LinearLayout tools=box(LinearLayout.HORIZONTAL);
        add(tools,button("+ Создать",true,()->groupDialog(false)),0,true);
        add(tools,button("Вступить",false,()->groupDialog(true)),8,true);
        add(intro,tools,14,false);
        add(intro,button("Друзья и личные сообщения",true,this::showFriends),10,false);add(page,intro,0,false);
        section(page,"СООБЩЕСТВА");
        CatalogPane catalog=catalogPane("Поиск сообщества по названию");
        add(page,button("Обновить список",false,this::home),14,false);
        request("communities",null,r->{
            communities=r.getJSONArray("communities");
            java.util.List<RoomCatalog.Entry> entries=new java.util.ArrayList<>();
            for(int i=0;i<communities.length();i++){
                JSONObject item=communities.getJSONObject(i);
                entries.add(new RoomCatalog.Entry(item.getLong("id"),item.getString("name"),"community",item.getString("role"),true));
            }
            bindCatalog(catalog,entries,false);
        },()->catalog.counts.setText("Не удалось загрузить список. Обновите его."));
    }
    private void groupDialog(boolean accept){
        if(busy){note("Дождитесь обновления.");return;}
        LinearLayout content=box(LinearLayout.VERTICAL);padded(content,20,8);
        EditText input=field(accept?"Код приглашения":"Название сообщества",InputType.TYPE_CLASS_TEXT|InputType.TYPE_TEXT_FLAG_NO_SUGGESTIONS);
        add(content,input,0,false);
        showDialog(new AlertDialog.Builder(this).setTitle(accept?"Вступить в сообщество":"Новое сообщество")
                .setView(content).setNegativeButton("Отмена",null).setPositiveButton(accept?"Вступить":"Создать",(d,i)->{
                    String value=input.getText().toString().trim();
                    if(value.isEmpty()){note("Заполните поле.");return;}
                    request("action",object("action",accept?"invite.accept":"community.create",accept?"code":"name",value),
                            r->channels(r.getLong("communityId"),"Каналы"),null);
                }));
    }
    private void channels(long id,String title) {
        channel=0;group=id;groupName=title;
        screen(title,"К серверам",this::home);
        request("communities/"+id,null,r->{
            if(r.getLong("id")!=id)throw new java.io.IOException();
            groupName=r.getString("name");screenHeading.setText(groupName);screenHeading.setContentDescription(groupName);screenHeading.setTooltipText(groupName);
            for(int i=0;i<communities.length();i++){
                JSONObject community=communities.optJSONObject(i);
                if(community!=null&&community.optLong("id")==id){community.put("name",groupName);break;}
            }
            if(currentRail!=null && !groupName.isEmpty()){
                currentRail.setText(new String(Character.toChars(groupName.codePointAt(0))).toUpperCase(java.util.Locale.ROOT));
                currentRail.setContentDescription("Сообщество "+groupName+", выбрано");
                if(currentRailName!=null)currentRailName.setText(groupName);
            }
            JSONArray members=r.getJSONArray("members"),list=r.getJSONArray("channels");
            boolean member=false;
            for(int i=0;i<members.length();i++)if(members.getJSONObject(i).getLong("id")==userId)member=true;
            LinearLayout summary=card(CARD);
            LinearLayout identity=box(LinearLayout.HORIZONTAL);identity.addView(avatar(groupName,id,42));
            LinearLayout labelBox=box(LinearLayout.VERTICAL);
            add(labelBox,label(groupName,17,WHITE,true),0,false);
            String role=r.getString("role");
            add(labelBox,label(roleName(role),12,LAVENDER,false),3,false);
            add(identity,labelBox,10,true);add(summary,identity,0,false);
            add(summary,label("Участников: "+members.length(),13,MUTED,false),10,false);
            add(page,summary,0,false);
            if(!member)add(page,label("Чаты и голос доступны участникам сообщества.",13,MUTED,false),10,false);
            java.util.List<RoomCatalog.Entry> entries=new java.util.ArrayList<>();
            for(int i=0;i<list.length();i++){
                JSONObject data=list.getJSONObject(i);String kind=data.getString("kind");
                if("text".equals(kind)||"voice".equals(kind))
                    entries.add(new RoomCatalog.Entry(data.getLong("id"),data.getString("name"),kind,role,member));
            }
            VoiceNavigation.Call call=callNav.active();
            if(call!=null&&!RoomCatalog.callAllowed(entries,call.channel)){exitVoice();note("Доступ к голосовому каналу закрыт.");}
            section(page,"КОМНАТЫ");
            CatalogPane catalog=catalogPane("Поиск комнаты по названию");
            bindCatalog(catalog,entries,true);
            section(page,"СООБЩЕСТВО");
            add(page,button("Обновить каналы",false,()->channels(id,groupName)),6,false);
            if(role.equals("moderator") || role.equals("owner") || role.equals("admin"))
                add(page,button("Управление",false,()->communitySettings(id)),8,false);
        },null);
    }
    private void communitySettings(long cid){
        if(busy){note("Дождитесь обновления.");return;}
        showDialog(new AlertDialog.Builder(this).setTitle("Управление сообществом")
            .setItems(new String[]{"Создать текстовый канал","Создать голосовой канал","Создать приглашение"},(d,i)->{
                if(cid!=group)return;
                if(i==2)request("action",object("action","invite.create","communityId",cid),r->showCode(r.getString("code")),null);
                else channelDialog(cid,i==0?"text":"voice");
            }).setNegativeButton("Закрыть",null));
    }
    private void channelDialog(long cid,String kind){
        LinearLayout content=box(LinearLayout.VERTICAL);padded(content,20,8);
        EditText field=field("Название канала",InputType.TYPE_CLASS_TEXT|InputType.TYPE_TEXT_FLAG_NO_SUGGESTIONS);
        add(content,field,0,false);
        showDialog(new AlertDialog.Builder(this).setTitle(kind.equals("text")?"Текстовый канал":"Голосовой канал")
            .setView(content).setNegativeButton("Отмена",null).setPositiveButton("Создать",(d,i)->{
                if(cid!=group)return;
                String name=field.getText().toString().trim();if(name.isEmpty()){note("Заполните название.");return;}
                request("action",object("action","channel.create","name",name,"kind",kind,"communityId",cid),r->channels(cid,groupName),null);
            }));
    }
    private LinearLayout memberRow(String name,long id,String detail,boolean on){
        LinearLayout row=box(LinearLayout.HORIZONTAL);row.setGravity(Gravity.CENTER_VERTICAL);
        row.addView(avatar(name,id,34));LinearLayout look=box(LinearLayout.VERTICAL);
        add(look,label("@"+name+(id==userId?" (вы)":""),15,WHITE,true),0,false);
        add(look,label(detail,12,on?GREEN:MUTED,false),3,false);
        add(row,look,10,true);padded(row,9,8);return row;
    }
    private void showMembers(){
        if(api==null || userId==0 || group==0 || dialog!=null)return;
        long cid=group;int ticket=generation;Api conn=api;
        ScrollView sc=new ScrollView(this);LinearLayout rows=box(LinearLayout.VERTICAL);
        rows.setGravity(Gravity.TOP);padded(rows,16,8);sc.addView(rows);
        add(rows,label("Загрузка участников…",14,MUTED,false),6,false);
        AlertDialog current=showDialog(new AlertDialog.Builder(this).setTitle("Участники")
            .setView(sc).setPositiveButton("Закрыть",null));
        worker.execute(()->{
            try{
                JSONObject data=conn.call("communities/"+cid,null);
                if(data.getLong("id")!=cid)throw new java.io.IOException();
                JSONArray members=data.getJSONArray("members");
                main.post(()->{
                    if(ticket!=generation || sceneChanged(conn,cid,current))return;
                    boolean stillMember=false;
                    for(int i=0;i<members.length();i++){
                        JSONObject p=members.optJSONObject(i);if(p!=null && p.optLong("id")==userId)stillMember=true;
                    }
                    if(!stillMember && callNav.active()!=null){exitVoice();paintVoice();}
                    rows.removeAllViews();add(rows,label("Участников: "+members.length(),13,MUTED,false),0,false);
                    for(int i=0;i<members.length();i++){
                        JSONObject p=members.optJSONObject(i);
                        if(p!=null && p.optLong("id")>0)add(rows,memberRow(p.optString("username"),p.optLong("id"),roleName(p.optString("role")),false),3,false);
                    }
                    if(members.length()==0)add(rows,label("В сообществе пока нет участников.",14,MUTED,false),10,false);
                });
            }catch(Exception ex){main.post(()->{
                if(sessionLost(conn,ex) || ticket!=generation || sceneChanged(conn,cid,current))return;
                if(ex instanceof Api.Failure){
                    int code=((Api.Failure)ex).status;
                    if((code==403 || code==404) && callNav.active()!=null){exitVoice();paintVoice();}
                }
                rows.removeAllViews();add(rows,label("Не удалось загрузить участников. Откройте список снова.",14,ERROR,false),6,false);
            });}
        });
    }
    private boolean sceneChanged(Api conn,long cid,AlertDialog current){
        return api!=conn || group!=cid || dialog!=current || !visible;
    }
    private void clearImage(){
        if(viewer!=null)viewer.setImageDrawable(null);
        if(displayed!=null){displayed.recycle();displayed=null;}
        displayedStream=0;displayedAt=0;clearRemoteTarget();
    }
    private void navigateVisual(long cid,long shown){
        if((visual!=null||visualJoining)&&(cid!=visualGroup||(shown!=0&&shown!=visualChannel)))exitVisual();
        if(visual!=null && shown==0)visual.watch(0);
        clearImage();main.removeCallbacks(visualTick);
        shownVisual=shown;visualArea=null;visualStreams=null;viewer=null;remoteArea=null;remoteActions=null;remoteStatus=null;remoteCharacter=null;
    }
    private void addVisualBar(){
        visualBar=card(SIDE);LinearLayout row=box(LinearLayout.HORIZONTAL);
        visualTitle=label("",13,LAVENDER,true);visualTitle.setMaxLines(2);add(row,visualTitle,0,true);
        Button back=button("Видео",false,()->{
            if(visualChannel!=0)leaveText(()->voiceRoom(visualChannel,visualName));
        });add(row,back,4,false);
        visualStopBar=button("Стоп",false,()->{
            MediaSession ms=visual;
            if(ms!=null&&ms.desktopBusy()){ms.stopDesktop();clearRemoteTarget();paintVisual();}
            else{exitVisual();paintVisual();}
        });add(row,visualStopBar,4,false);
        add(visualBar,row,0,false);panel(root,visualBar,8,5,false);visualBar.setVisibility(View.GONE);
    }
    private void addVideoPane(long id,String name){
        section(page,"ВИДЕО И ДЕМОНСТРАЦИЯ");
        visualArea=card(CARD);add(page,visualArea,8,false);
        add(visualArea,label("Видео передаётся участникам этого канала. Управлять компьютером Windows можно только по отдельному разрешению ведущего и после его включения. Android не принимает удалённый ввод.",13,MUTED,false),0,false);
        Button join=button("Подключить видео",true,()->joinVisual(id,name));add(visualArea,join,10,false);
        visualStatus=label("",13,MUTED,false);add(visualArea,visualStatus,8,false);
        Spinner profiles=new Spinner(this);
        String[] labels={"Совместимый · до 640 / 3 кадр/с","Плавно · до 640 / 8 кадр/с","Чётко · камера 960 / 10, экран 1280 / 6"};
        ArrayAdapter<String> adapter=new ArrayAdapter<>(this,android.R.layout.simple_spinner_dropdown_item,labels);
        profiles.setAdapter(adapter);profiles.setSelection(quality);
        profiles.setContentDescription("Качество видео");
        profiles.setOnItemSelectedListener(new android.widget.AdapterView.OnItemSelectedListener(){
            public void onItemSelected(AdapterView<?> a,View v,int pos,long row){quality=pos;}
            public void onNothingSelected(AdapterView<?> a){}
        });
        add(visualArea,profiles,8,false);
        add(visualArea,label("Новые профили видны обновлённым клиентам. Для старых выберите совместимый. Размер и частота — пределы, фактическая скорость зависит от устройства и сети. Выбор действует при следующем запуске источника.",12,MUTED,false),5,false);
        LinearLayout controls=box(LinearLayout.HORIZONTAL);
        add(controls,button("Камера",false,this::cameraDialog),0,true);
        add(controls,button("Экран",false,this::requestScreen),5,true);
        add(visualArea,controls,8,false);
        add(visualArea,button("Остановить свою трансляцию",false,this::stopSource),8,false);
        section(visualArea,"ТРАНСЛЯЦИИ");
        visualStreams=box(LinearLayout.VERTICAL);add(visualArea,visualStreams,0,false);
        viewer=new DesktopViewerWidgets.Preview(this);viewer.setBackground(shape(RAIL));viewer.setScaleType(ImageView.ScaleType.FIT_CENTER);
        viewer.setContentDescription("Просмотр трансляции. При разрешённом управлении касание только выбирает точку; для клика нажмите отдельную кнопку.");
        visualArea.addView(viewer,new LinearLayout.LayoutParams(-1,px(218)));viewer.setVisibility(View.GONE);
        viewer.setOnTouchListener((v,event)->{
            MediaSession ms=visual;
            if(ms==null||displayed==null)return false;
            if(ms.desktopBusy()){
                int code=event.getActionMasked();
                if(code==android.view.MotionEvent.ACTION_CANCEL){clearRemoteTarget();v.getParent().requestDisallowInterceptTouchEvent(false);updateRemotePanel(ms);return true;}
                if(code!=android.view.MotionEvent.ACTION_DOWN&&code!=android.view.MotionEvent.ACTION_MOVE&&code!=android.view.MotionEvent.ACTION_UP)return false;
                if(!desktopUiReady(ms)){clearRemoteTarget();updateRemotePanel(ms);return false;}
                MediaSession.Stream stream=ms.watchedStream();
                remoteTarget.bind(stream.id,ms.desktopGrant());
                if(!remoteTarget.select(event.getX(),event.getY(),v.getWidth(),v.getHeight(),stream.w,stream.h)){
                    clearRemoteTarget();updateRemotePanel(ms);return false;
                }
                if(code==android.view.MotionEvent.ACTION_DOWN)v.getParent().requestDisallowInterceptTouchEvent(true);
                if(code==android.view.MotionEvent.ACTION_UP)v.getParent().requestDisallowInterceptTouchEvent(false);
                viewer.marker(remoteTarget.x(),remoteTarget.y());ms.desktopMove(remoteTarget.x(),remoteTarget.y());
                updateRemotePanel(ms);return true; // Never clicks or holds a button.
            }
            if(!ms.pointerAllowed())return false;
            int code=event.getActionMasked();if(code!=android.view.MotionEvent.ACTION_DOWN&&code!=android.view.MotionEvent.ACTION_MOVE&&code!=android.view.MotionEvent.ACTION_UP)return false;
            MediaSession.Stream stream=ms.watchedStream();
            if(stream==null||displayedStream!=stream.id)return false;
            int[] pos=VisualImage.normalize(event.getX(),event.getY(),v.getWidth(),v.getHeight(),stream.w,stream.h);
            if(pos!=null)ms.pointer(pos[0],pos[1]);return true;
        });
        addRemotePane();paintVisual();
    }
    private void clearRemoteTarget(){
        remoteTarget.clear();
        if(viewer!=null)viewer.marker(-1,-1);
        clearRemoteCharacter();
    }
    private void clearRemoteCharacter(){
        if(remoteCharacter!=null){
            remoteCharacter.setText("");
            if(remoteCharacter.hasFocus()){
                android.view.inputmethod.InputMethodManager ime=getSystemService(android.view.inputmethod.InputMethodManager.class);
                if(ime!=null)ime.hideSoftInputFromWindow(remoteCharacter.getWindowToken(),0);
                remoteCharacter.clearFocus();
            }
        }
    }
    private boolean freshDisplayed(MediaSession ms){
        return visible&&hasWindowFocus()&&ms!=null&&visual==ms&&shownVisual==visualChannel&&displayed!=null&&
                displayedStream==ms.watched()&&displayedStream!=0&&displayedAt>0&&android.os.SystemClock.elapsedRealtime()-displayedAt<=DesktopControl.FRAME_MS;
    }
    private boolean desktopUiReady(MediaSession ms){return freshDisplayed(ms)&&ms.desktopAllowed();}
    private void addRemotePane(){
        remoteArea=card(SIDE);add(visualArea,remoteArea,8,false);remoteArea.setVisibility(View.GONE);
        remoteStatus=label("",13,LAVENDER,true);remoteStatus.setAccessibilityLiveRegion(View.ACCESSIBILITY_LIVE_REGION_POLITE);
        add(remoteArea,remoteStatus,0,false);
        remoteRequest=button("Запросить управление",false,()->{
            MediaSession ms=visual;
            if(ms==null||!visible||!hasWindowFocus())return;
            if(ms.desktopBusy()){ms.stopDesktop();clearRemoteTarget();paintVisual();}
            else if(freshDisplayed(ms)&&ms.desktopRequestAvailable())ms.requestDesktop();
        });add(remoteArea,remoteRequest,6,false);
        remoteActions=box(LinearLayout.VERTICAL);add(remoteArea,remoteActions,8,false);
        add(remoteActions,label("Коснитесь изображения, чтобы выбрать точку; нажмите кнопку для клика. Передавайте только обычный текст, не пароли или коды.",12,MUTED,false),0,false);
        LinearLayout clicks=box(LinearLayout.HORIZONTAL);
        remoteLeft=button("Левый клик",true,()->desktopClick("left"));add(clicks,remoteLeft,0,true);
        remoteRight=button("Правый клик",false,()->desktopClick("right"));add(clicks,remoteRight,4,true);
        add(remoteActions,clicks,6,false);
        LinearLayout wheel=box(LinearLayout.HORIZONTAL);
        remoteUp=button("Прокрутка ↑",false,()->desktopScroll(1));add(wheel,remoteUp,0,true);
        remoteDown=button("Прокрутка ↓",false,()->desktopScroll(-1));add(wheel,remoteDown,4,true);
        add(remoteActions,wheel,6,false);
        remoteCharacter=new DesktopViewerWidgets.CharacterField(this);remoteCharacter.setTextColor(WHITE);
        remoteCharacter.setHintTextColor(MUTED);remoteCharacter.setHint("Один обычный символ");
        remoteCharacter.setContentDescription("Символ для удалённого компьютера, не пароль");
        add(remoteActions,remoteCharacter,6,false);
        remoteSend=button("Ввести символ",false,this::desktopSendCharacter);add(remoteActions,remoteSend,4,false);
        remoteCharacter.setOnEditorActionListener((v,id,event)->{
            if(id==android.view.inputmethod.EditorInfo.IME_ACTION_SEND){desktopSendCharacter();return true;}return false;
        });
        // Inline keys instead of a popup: no window focus handoff mid-grant.
        remoteKeys.clear();
        String[] labels={"Enter","Tab","⌫","Del","Esc","↑","↓","←","→","Home","End","PgUp","PgDn"};
        for(int i=0;i<DESKTOP_KEYS.length;i+=3){
            LinearLayout row=box(LinearLayout.HORIZONTAL);
            for(int j=i;j<Math.min(i+3,DESKTOP_KEYS.length);j++){
                final String key=DESKTOP_KEYS[j];
                Button b=button(labels[j],false,()->desktopSendKey(key));b.setTextSize(12);b.setContentDescription("Клавиша "+key);
                remoteKeys.add(b);add(row,b,j==i?0:3,true);
            }
            add(remoteActions,row,4,false);
        }
    }
    private void desktopClick(String type){
        MediaSession ms=visual;
        if(!desktopUiReady(ms)||!remoteTarget.same(ms.watched(),ms.desktopGrant()))return;
        if(ms.desktopClick(remoteTarget.x(),remoteTarget.y(),type)){
            if("left".equals(type))remoteTarget.leftClick();
        }else note("Клик не передан. Проверьте связь.");
        updateRemotePanel(ms);
    }
    private void desktopScroll(int delta){
        MediaSession ms=visual;
        if(!desktopUiReady(ms)||!remoteTarget.same(ms.watched(),ms.desktopGrant()))return;
        if(!ms.desktopScroll(remoteTarget.x(),remoteTarget.y(),delta))note("Прокрутка не передана.");
    }
    private void desktopSendKey(String key){
        MediaSession ms=visual;
        if(!desktopUiReady(ms)||!remoteTarget.same(ms.watched(),ms.desktopGrant())||!remoteTarget.clicked())return;
        if(!ms.desktopKey(key))note("Клавиша не передана. Проверьте связь.");
    }
    private void desktopSendCharacter(){
        MediaSession ms=visual;
        if(remoteCharacter==null||!desktopUiReady(ms)||!remoteTarget.same(ms.watched(),ms.desktopGrant())||!remoteTarget.clicked())return;
        String value=remoteCharacter.getText().toString();
        if(!DesktopControl.scalar(value)){note("Введите ровно один обычный символ.");return;}
        if(ms.desktopText(value))remoteCharacter.setText("");
        else note("Символ не передан. Проверьте связь.");
    }
    private void updateRemotePanel(MediaSession ms){
        if(remoteArea==null||remoteStatus==null)return;
        MediaSession.Stream stream=ms==null?null:ms.watchedStream();
        boolean screen=stream!=null&&"screen".equals(stream.kind);
        remoteArea.setVisibility(screen?View.VISIBLE:View.GONE);
        if(!screen){remoteTarget.bind(0,0);clearRemoteTarget();return;}
        boolean busy=ms.desktopBusy(),armed=ms.desktopArmed(),ready=desktopUiReady(ms);
        remoteTarget.bind(stream.id,ms.desktopGrant());
        if(!ready&&remoteTarget.selected())clearRemoteTarget();
        if(viewer!=null)viewer.marker(remoteTarget.x(),remoteTarget.y());
        String host=busy?ms.desktopHost():ms.name(stream.owner);
        String status=ms.version()!=3?"Старый сервер: управление недоступно.":
            !stream.desktopCapable?"Владелец не предлагает удалённое управление.":
            ms.desktopPending()?"Ожидаем разрешения "+host:
            ms.desktopAwaitingArm()?"Разрешено "+host+" · ожидаем включения · "+ms.desktopRemaining()+" с":
            armed?"Управление "+host+" · "+ms.desktopRemaining()+" с"+(ready?"":" · ожидаем свежий кадр"):
            ms.desktopSourceActive()?"Остановите свою трансляцию перед управлением.":
            ms.pointerBusy()?"Сначала завершите визуальный указатель.":
            "Запросите управление у "+host+". Только после явного разрешения.";
        if(!status.contentEquals(remoteStatus.getText()))remoteStatus.setText(status);
        remoteRequest.setVisibility(ms.version()==3&&stream.desktopCapable?View.VISIBLE:View.GONE);
        remoteRequest.setText(busy?"Стоп управления":"Запросить управление");
        remoteRequest.setEnabled(busy||freshDisplayed(ms)&&ms.desktopRequestAvailable());
        remoteActions.setVisibility(armed?View.VISIBLE:View.GONE);
        boolean selected=ready&&remoteTarget.same(stream.id,ms.desktopGrant()),typing=selected&&remoteTarget.clicked();
        remoteLeft.setEnabled(selected);remoteRight.setEnabled(selected);remoteUp.setEnabled(selected);remoteDown.setEnabled(selected);
        remoteCharacter.setEnabled(typing);remoteSend.setEnabled(typing);for(Button key:remoteKeys)key.setEnabled(typing);
        if(!typing&&(remoteCharacter.length()>0||remoteCharacter.hasFocus()))clearRemoteCharacter();
    }
    private void updateVisualBar(MediaSession ms){
        if(visualTitle==null||visualStopBar==null)return;
        boolean busy=ms!=null&&ms.desktopBusy();
        String title="Видео · "+visualName+(ProjectionService.sharing(ms)?" · экран открыт":"");
        if(busy)title="Управление · "+ms.desktopHost()+(ms.desktopPending()?" · запрос":" · "+ms.desktopRemaining()+" с");
        if(!title.contentEquals(visualTitle.getText()))visualTitle.setText(title);
        visualStopBar.setText(busy?"Стоп управления":"Стоп");
    }
    private VisualProfile visualProfile(MediaSession ms,boolean screen){return VisualProfile.choose(ms.version(),quality,screen);}
    private int maxVideo(VisualProfile profile){return VisualProfile.side(quality,profile);}
    private int videoFps(VisualProfile profile){return VisualProfile.rate(quality,profile);}
    private void joinVisual(long cid,String name){
        if(!visible||api==null||visual!=null||visualJoining)return;
        int epoch=++visualEpoch;long gid=group,self=userId;Api conn=api;
        visualGroup=gid;visualChannel=cid;visualName=name;visualJoining=true;paintVisual();
        worker.execute(()->{
            try{
                Api.MediaTicket grant=conn.visualTicket("communities/"+gid+"/channels/"+cid+"/media-ticket");
                String ticket=grant.value;
                main.post(()->{
                    if(epoch!=visualEpoch||!visible||api!=conn)return;
                    visualJoining=false;
                    visual=new MediaSession(gid,cid,self,new MediaSession.Events(){
                        public void changed(){main.removeCallbacks(visualRefresh);main.post(()->{if(epoch==visualEpoch)visualRefresh.run();});}
                        public void ended(String why){main.post(()->{
                            if(epoch!=visualEpoch)return;
                            exitVisual();paintVisual();
                            if("session".equals(why)){login("Сеанс завершён. Войдите снова.");return;}
                            if(visible)note("Видео отключено.");
                        });}
                    },grant.version);
                    try{visual.connect(conn.origin,ticket);paintVisual();}
                    catch(RuntimeException ex){exitVisual();paintVisual();note("Видео недоступно.");}
                });
            }catch(Exception e){main.post(()->{
                if(sessionLost(conn,e)||epoch!=visualEpoch)return;
                exitVisual();paintVisual();note("Видео недоступно. Проверьте сервер и канал.");
            });}
        });
    }
    private boolean visualReady(){
        if(visual==null||!visual.ready()||!visible){note("Сначала подключите видео в канале.");return false;}
        return true;
    }
    private void paintVisual(){
        if(visualBar==null)return;
        MediaSession ms=visual;
        boolean active=ms!=null||visualJoining;
        visualBar.setVisibility(active?View.VISIBLE:View.GONE);
        if(active)updateVisualBar(ms);
        if(ms!=null && ms.own()==null && camera!=null){camera.close();camera=null;}
        if(visualArea==null||visualStreams==null)return;
        updateVisualStatus(ms);
        visualStreams.removeAllViews();
        if(ms!=null&&ms.ready()){
            int count=0;
            for(MediaSession.Stream stream:ms.streams()){
                if(stream.owner==userId)continue;count++;
                boolean watching=ms.watched()==stream.id;
                add(visualStreams,button((stream.kind.equals("screen")?"Экран · ":"Камера · ")+ms.name(stream.owner)+" · "+stream.w+"×"+stream.h+" / "+stream.fps+(watching?" · просмотр":""),false,
                    ()->{if(visual==ms){ms.watch(watching?0:stream.id);clearImage();paintVisual();}}),6,false);
            }
            if(count==0)add(visualStreams,label("Других активных трансляций нет.",13,MUTED,false),8,false);
            MediaSession.Stream watching=ms.watchedStream();
            if(watching!=null){
                add(visualStreams,button("Закрыть просмотр",false,()->{ms.watch(0);clearImage();paintVisual();}),6,false);
                if(watching.control&&!ms.desktopBusy()&&watching.desktopController==0) add(visualStreams,button(ms.pointerAllowed()?"Отозвать указатель":"Попросить указатель",false,()->{
                    if(ms.pointerAllowed())ms.revoke();else ms.requestPointer();paintVisual();
                }),6,false);
                if(ms.pointerAllowed())add(visualStreams,label("Разрешён визуальный указатель. Проведите пальцем по изображению; клики и клавиши не передаются.",12,GREEN,false),6,false);
            }
        }
        if(viewer!=null)viewer.setVisibility(ms!=null&&ms.watched()!=0?View.VISIBLE:View.GONE);
        updateRemotePanel(ms);
        main.removeCallbacks(visualTick);
        if(visible&&ms!=null&&viewer!=null&&(ms.own()!=null||ms.watched()!=0))main.post(visualTick);
        if(ms==null||ms.watched()==0)clearImage();
    }
    private void updateVisualStatus(MediaSession ms){
        if(visualStatus==null)return;
        if(ms==null||!ms.ready()){visualStatus.setText(visualJoining?"Подключение…":"Видео не подключено");return;}
        MediaSession.Stream stream=ms.own();
        String value=stream==null?"Видео подключено":stream.kind.equals("screen")?"Идёт демонстрация экрана":"Камера включена";
        if(ms.version()==1)value+=" · совместимость со старым сервером";
        if(stream!=null)value+="\n"+stream.w+"×"+stream.h+" · до "+stream.fps+" кадр/с · "+stream.profile.wire+
            " · передано "+ms.sent()+", пропущено "+ms.dropped();
        if(!ms.note().isEmpty())value+="\n"+ms.note();
        visualStatus.setText(value);
    }
    private void renderVisual(){
        MediaSession ms=visual;
        if(!visible||viewer==null||ms==null||(ms.own()==null&&ms.watched()==0))return;
        long now=android.os.SystemClock.elapsedRealtime();
        if(now-lastVisualStats>=1000){updateVisualStatus(ms);lastVisualStats=now;}
        VisualImage.Frame f=ms.takeFrame();
        if(f!=null&&f.stream==ms.watched()){
            android.graphics.Bitmap image=android.graphics.BitmapFactory.decodeByteArray(f.jpeg,0,f.jpeg.length);
            if(image!=null){
                android.graphics.Bitmap old=displayed;displayed=image;displayedStream=f.stream;
                viewer.setImageBitmap(image);displayedAt=android.os.SystemClock.elapsedRealtime();if(old!=null)old.recycle();
            }
        }
        updateRemotePanel(ms);updateVisualBar(ms);
        MediaSession.Stream watching=ms.watchedStream();
        main.postDelayed(visualTick,watching==null?500:Math.max(70,1000/watching.fps));
    }
    private void cameraDialog(){
        if(!visualReady())return;
        if(visual.own()!=null||visual.pending()){note("Сначала остановите текущую трансляцию.");return;}
        if(checkSelfPermission(android.Manifest.permission.CAMERA)!=android.content.pm.PackageManager.PERMISSION_GRANTED){
            visualPermission=true;requestPermissions(new String[]{android.Manifest.permission.CAMERA},CAMERA_PERMISSION);return;
        }
        java.util.List<CameraVisual.Choice> list=CameraVisual.choices(this);
        if(list.isEmpty()){note("Камеры недоступны.");return;}
        String[] names=new String[list.size()];for(int i=0;i<list.size();i++)names[i]=list.get(i).label;
        showDialog(new AlertDialog.Builder(this).setTitle("Выбрать камеру")
            .setItems(names,(d,i)->startCamera(list.get(i).id)).setNegativeButton("Отмена",null));
    }
    private void startCamera(String id){
        if(!visualReady()||checkSelfPermission(android.Manifest.permission.CAMERA)!=android.content.pm.PackageManager.PERMISSION_GRANTED)return;
        MediaSession ms=visual;int epoch=visualEpoch;
        VisualProfile profile=visualProfile(ms,false);
        int rotation=getWindowManager().getDefaultDisplay().getRotation()*90;
        boolean landscape=rotation==90||rotation==270;
        int[] size=VisualImage.fit(landscape?1280:720,landscape?720:1280,maxVideo(profile),profile);
        int fps=videoFps(profile);
        ms.start("camera",size[0],size[1],fps,profile,new MediaSession.Start(){
            public void ready(MediaSession.Stream stream){main.post(()->{
                if(epoch!=visualEpoch||visual!=ms||!visible){ms.stop();return;}
                camera=new CameraVisual(MainActivity.this,id,size[0],size[1],fps,rotation,profile,new VisualCapture.Sink(){
                    public boolean frame(byte[] jpeg){return ms.frame(stream.id,jpeg);}
                    public void dropped(){ms.droppedFrame(stream.id);}
                    public void ended(String why){main.post(()->{if(visual==ms){stopCamera();note(why);paintVisual();}});}
                });camera.start();paintVisual();
            });}
            public void failed(String why){main.post(()->{if(visual==ms)note("Камера не подключена.");});}
        });
    }
    private void stopCamera(){
        CameraVisual current=camera;camera=null;if(current!=null){current.close();if(visual!=null)visual.stop();}
        else if(visual!=null&&visual.own()!=null&&visual.own().kind.equals("camera"))visual.stop();
    }
    private void requestScreen(){
        if(!visualReady())return;
        if(visual.own()!=null||visual.pending()||ProjectionService.sharing(visual)){note("Сначала остановите текущую трансляцию.");return;}
        if(android.os.Build.VERSION.SDK_INT>=33&&checkSelfPermission(android.Manifest.permission.POST_NOTIFICATIONS)!=android.content.pm.PackageManager.PERMISSION_GRANTED){
            visualPermission=true;requestPermissions(new String[]{android.Manifest.permission.POST_NOTIFICATIONS},SCREEN_PERMISSION);return;
        }
        if(!ProjectionService.notifications(this)){note("Включите уведомления Takt: демонстрация требует видимой кнопки остановки.");return;}
        showDialog(new AlertDialog.Builder(this).setTitle("Демонстрация экрана")
            .setMessage("Участники канала увидят выбранный экран или приложение, даже когда вы выйдете в другое приложение. Не показывайте пароли и личные данные. Камера и микрофон в фоне не используются. Остановить можно через уведомление.")
            .setNegativeButton("Отмена",null).setPositiveButton("Выбрать экран",(d,i)->{
                if(!visualReady())return;
                screenConsent=visual;
                try{
                    android.media.projection.MediaProjectionManager manager=getSystemService(android.media.projection.MediaProjectionManager.class);
                    startActivityForResult(manager.createScreenCaptureIntent(),SCREEN_RESULT);
                }catch(RuntimeException ex){screenConsent=null;note("Демонстрация недоступна.");}
            }));
    }
    @Override protected void onActivityResult(int code,int result,android.content.Intent data){
        super.onActivityResult(code,result,data);
        if(code==AVATAR_RESULT){avatarResult(result,data);return;}
        if(code!=SCREEN_RESULT)return;
        MediaSession requested=screenConsent;screenConsent=null;
        if(result!=RESULT_OK||data==null||requested==null||visual!=requested||!requested.ready()){
            if(visual!=null&&visible)note("Демонстрация не началась.");return;
        }
        android.util.DisplayMetrics metrics=new android.util.DisplayMetrics();getWindowManager().getDefaultDisplay().getRealMetrics(metrics);
        VisualProfile profile=visualProfile(requested,true);
        int[] size=VisualImage.fit(metrics.widthPixels,metrics.heightPixels,maxVideo(profile),profile);
        if(!ProjectionService.launch(this,requested,data,size[0],size[1],metrics.densityDpi,videoFps(profile),profile)){
            note("Не удалось начать демонстрацию. Проверьте уведомления.");return;
        }
        paintVisual();
    }
    private void stopSource(){
        if(ProjectionService.sharing(visual)){exitVisual();paintVisual();return;}
        stopCamera();if(visual!=null&&visual.pending())visual.close("left");paintVisual();
    }
    private void exitVisual(){
        visualEpoch++;visualJoining=false;screenConsent=null;visualPermission=false;
        main.removeCallbacks(visualTick);main.removeCallbacks(visualRefresh);clearImage();
        CameraVisual current=camera;camera=null;if(current!=null)current.close();
        MediaSession ms=visual;visual=null;
        if(ms!=null){ProjectionService.stop(this,ms);ms.close("left");}
        visualGroup=visualChannel=0;visualName="";
    }
    private void addVoiceBar() {
        // The controls are outside the scrolling chat/catalog, including when a keyboard is open.
        voiceBar=box(LinearLayout.VERTICAL);
        voiceBar.setBackground(shape(SIDE));
        voiceBar.setPadding(px(12),px(7),px(12),px(6));
        voiceTitle=label("",14,LAVENDER,true);
        voiceTitle.setSingleLine(true);
        voiceTitle.setEllipsize(android.text.TextUtils.TruncateAt.END);
        LinearLayout top=box(LinearLayout.HORIZONTAL);add(top,voiceTitle,0,true);
        audioVoice=button("Звук",false,this::showAudioSettings);audioVoice.setTextSize(13);
        audioVoice.setContentDescription("Настройки устройств и громкости участников");add(top,audioVoice,8,false);
        add(voiceBar,top,0,false);
        voiceState=label("",14,WHITE,true);
        voiceState.setAccessibilityLiveRegion(View.ACCESSIBILITY_LIVE_REGION_POLITE);
        add(voiceBar,voiceState,0,false);
        LinearLayout row=box(LinearLayout.HORIZONTAL);
        micVoice=button("Микрофон",false,this::toggleMic);
        add(row,micVoice,0,true);
        rosterVoice=button("К голосу",false,()->{
            VoiceNavigation.Call call=callNav.active();
            if(call!=null)leaveText(()->{
                if(callNav.isCurrent(call))voiceRoom(call.channel,call.name);
            });
        });
        add(row,rosterVoice,4,true);
        Button leave=button("Покинуть",false,()->{exitVoice();paintVoice();});
        leave.setTextColor(ERROR);buttonSurface(leave,SELECT,10);
        add(row,leave,4,true);add(voiceBar,row,3,false);
        panel(root,voiceBar,8,6,false);
    }
    private void voiceRoom(long id,String name) {
        channel=0;
        screen("Голос · "+name,"К каналам",()->channels(group,groupName),id,name);
        LinearLayout intro=card(CARD);
        TextView icon=label("◖  Голосовая комната",13,LAVENDER,true);add(intro,icon,0,false);
        add(intro,label(name,20,WHITE,true),6,false);
        add(intro,label("Войдите, чтобы услышать друзей. Микрофон выключен до вашего разрешения.",14,MUTED,false),8,false);
        joinVoice=button("Войти без микрофона",true,this::joinCall);add(intro,joinVoice,16,false);
        add(intro,button("Звуковые устройства",false,this::showAudioSettings),8,false);
        add(page,intro,0,false);
        voiceRoster=card(CARD);add(page,voiceRoster,12,false);
        addVideoPane(id,name);
        add(page,label("Голос остаётся подключён при чтении чатов сообщества. В фоне связь отключается. Сквозного шифрования нет.",13,MUTED,false),14,false);
        paintVoice();
    }
    private void saveSoundNow(){
        main.removeCallbacks(saveSound);
        if(soundDirty && !soundScope.isEmpty() && preferenceStore!=null){
            preferenceStore.save(soundScope,sound);soundDirty=false;
        }
    }
    private void soundChanged(){
        soundDirty=true;
        main.removeCallbacks(saveSound);main.postDelayed(saveSound,300);
    }
    private android.media.AudioManager audioManager(){return getSystemService(android.media.AudioManager.class);}
    private String routeChoice(boolean input){
        String key=input?sound.input():sound.output();
        if(key.isEmpty())return "Системное устройство";
        VoiceRoute.Device device=VoiceRoute.find(AndroidVoiceDevices.enumerate(audioManager(),input).choices,key);
        return device==null?"Ранее выбранное недоступно":device.label;
    }
    private void refreshSoundStatus(){
        if(soundDialog==null || soundDialog!=dialog || soundStatus==null)return;
        VoiceRoute.Snapshot route=voice!=null&&voice.joined()?voice.routes():VoiceRoute.Snapshot.EMPTY;
        boolean active=callNav.active()!=null,hot=voice!=null&&voice.wanted();
        String state=hot?(voice.sending()?"Микрофон включён":"Микрофон ожидает включения"):"Микрофон выключен";
        String value=state+(voice!=null&&voice.joined()?(voice.version()==2?" · HD 16 кГц":" · 8 кГц (совмест.)"):"")+"\nФактический вход: "+route.input+"\nФактический вывод: "+route.output;
        if(soundMute!=null)soundMute.setEnabled(hot);
        if(soundLeave!=null)soundLeave.setEnabled(active);
        if(!route.problem.isEmpty())value+="\n"+route.problem;
        soundStatus.setText(value);
    }
    private void attachSoundControls(LinearLayout content){
        LinearLayout row=box(LinearLayout.HORIZONTAL);
        soundMute=button("Выключить микр.",false,()->{if(voice!=null && voice.wanted()){voice.mic(false);paintVoice();}});
        soundLeave=button("Выйти из голоса",false,()->{exitVoice();paintVoice();});
        add(row,soundMute,0,true);add(row,soundLeave,5,true);add(content,row,8,false);
    }
    private void showAudioSettings(){
        if(userId==0||api==null||!visible)return;
        ScrollView sc=new ScrollView(this);LinearLayout content=box(LinearLayout.VERTICAL);
        content.setGravity(Gravity.TOP);padded(content,16,10);sc.addView(content);
        section(content,"УСТРОЙСТВА");
        add(content,button("Микрофон · "+routeChoice(true),false,()->chooseAudioDevice(true)),8,false);
        add(content,button("Вывод · "+routeChoice(false),false,()->chooseAudioDevice(false)),8,false);
        TextView actual=label("",13,MUTED,false);actual.setAccessibilityLiveRegion(View.ACCESSIBILITY_LIVE_REGION_POLITE);
        add(content,actual,12,false);
        attachSoundControls(content);
        add(content,label("Android может связать микрофон с гарнитурой. После смены устройства включите микрофон вручную. Если выбранный вывод пропал или не подтверждён, звук приостанавливается до нового выбора.",13,MUTED,false),10,false);
        if(android.os.Build.VERSION.SDK_INT<31)
            add(content,label("На Android 10–11 Bluetooth для звонка выбирайте через системный маршрут.",12,MUTED,false),8,false);
        if(voice!=null && voice.joined()){
            section(content,"ГРОМКОСТЬ СОБЕСЕДНИКОВ");
            add(content,label("Только у вас. 100% — обычная громкость; 0% или «Приглушить» — тишина.",13,MUTED,false),8,false);
            for(VoiceWire.Peer p:voice.peers())if(p.id!=userId)add(content,volumeCard(p),10,false);
            add(content,button("Обновить участников",false,this::showAudioSettings),10,false);
        }
        AlertDialog current=showDialog(new AlertDialog.Builder(this).setTitle("Звук").setView(sc).setPositiveButton("Закрыть",null));
        soundDialog=current;soundStatus=actual;refreshSoundStatus();
    }
    private void chooseAudioDevice(boolean input){
        if(userId==0||!visible)return;
        // Route picker may cover the call controls. Stop capture and require manual re-enable.
        if(voice!=null && voice.wanted()){voice.mic(false);paintVoice();Toast.makeText(this,"Микрофон выключен для выбора устройства.",Toast.LENGTH_SHORT).show();}
        String old=input?sound.input():sound.output();
        java.util.List<VoiceRoute.Device> choices=AndroidVoiceDevices.enumerate(audioManager(),input).choices;
        java.util.ArrayList<String> names=new java.util.ArrayList<>(),keys=new java.util.ArrayList<>();
        names.add("Системное устройство");keys.add(VoiceSettings.SYSTEM);
        java.util.ArrayList<String> rejected=new java.util.ArrayList<>();
        for(VoiceRoute.Device d:choices){
            if(!d.selectable || VoiceRoute.find(choices,d.key)==null){rejected.add(d.label);continue;}
            names.add(d.label);keys.add(d.key);
        }
        final int[] picked={keys.indexOf(old)};
        String heading=input?"Выбор микрофона":"Выбор вывода";
        if(!rejected.isEmpty())heading+=" · неподдерживаемых: "+rejected.size();
        String note=rejected.isEmpty()?"": "Android не предоставляет прямой выбор для: "+String.join(", ",rejected)+". Системный маршрут может их использовать.";
        AlertDialog.Builder builder=new AlertDialog.Builder(this).setTitle(heading)
            .setSingleChoiceItems(names.toArray(new String[0]),picked[0],(d,i)->picked[0]=i)
            .setNegativeButton("Отмена",(d,i)->showAudioSettings())
            .setPositiveButton("Применить",(d,i)->{
                if(picked[0]<0 || userId==0 || !visible){showAudioSettings();return;}
                String key=keys.get(picked[0]);
                // Recheck actual availability after the picker has been open.
                if(!VoiceRoute.usable(AndroidVoiceDevices.enumerate(audioManager(),input).choices,key)){
                    Toast.makeText(this,"Устройство больше не доступно.",Toast.LENGTH_LONG).show();showAudioSettings();return;
                }
                String in=input?key:sound.input(),out=input?sound.output():key;
                if(voice!=null)voice.selectRoutes(in,out);
                sound.routes(in,out);soundChanged();saveSoundNow();
                paintVoice();showAudioSettings();
            });
        if(!note.isEmpty())builder.setNeutralButton("Почему?",(d,i)->showDialog(new AlertDialog.Builder(this)
                .setTitle("Недоступные устройства").setMessage(note).setPositiveButton("Назад",(a,b)->chooseAudioDevice(input))));
        showDialog(builder);
    }
    private VoiceWire.Peer peer(long id){
        if(voice==null || !voice.joined() || id==userId)return null;
        for(VoiceWire.Peer p:voice.peers())if(p.id==id)return p;return null;
    }
    private void changeLevel(long id,int gain,boolean mute){
        if(peer(id)==null)return;
        voice.localLevel(id,gain,mute);soundChanged();paintVoice();
    }
    private LinearLayout volumeCard(VoiceWire.Peer p){
        LinearLayout row=card(CARD);add(row,memberRow(p.name,p.id,"Локальная громкость",false),0,false);
        VoiceSettings.Level current=sound.level(p.id);
        TextView value=label(current.mute?"Приглушён · "+current.gain+"%":current.gain+"%",14,LAVENDER,true);
        add(row,value,4,false);
        SeekBar slider=new SeekBar(this);slider.setMax(VoiceSettings.MAX_GAIN);slider.setProgress(current.gain);
        slider.setContentDescription("Громкость "+p.name+" от 0 до 200 процентов");
        slider.setProgressTintList(ColorStateList.valueOf(LAVENDER));slider.setThumbTintList(ColorStateList.valueOf(ACCENT));
        slider.setMinimumHeight(px(48));add(row,slider,0,false);
        Button mute=button(current.mute?"Слышать":"Приглушить",false,null);
        Runnable refresh=()->{
            VoiceSettings.Level l=sound.level(p.id);
            boolean present=peer(p.id)!=null;
            value.setText(!present?"Участник вышел":(l.mute?"Приглушён · ":"")+l.gain+"%");
            slider.setEnabled(present);mute.setEnabled(present);
            mute.setText(l.mute?"Слышать":"Приглушить");
        };
        slider.setOnSeekBarChangeListener(new SeekBar.OnSeekBarChangeListener(){
            @Override public void onStartTrackingTouch(SeekBar b){}
            @Override public void onStopTrackingTouch(SeekBar b){saveSoundNow();}
            @Override public void onProgressChanged(SeekBar b,int progress,boolean fromUser){
                if(fromUser){changeLevel(p.id,progress,sound.level(p.id).mute);refresh.run();}
            }
        });
        mute.setOnClickListener(v->{VoiceSettings.Level l=sound.level(p.id);changeLevel(p.id,l.gain,!l.mute);refresh.run();saveSoundNow();});
        add(row,mute,4,false);return row;
    }
    private void showParticipantVolume(long id){
        VoiceWire.Peer p=peer(id);if(p==null)return;
        LinearLayout content=box(LinearLayout.VERTICAL);padded(content,12,8);
        TextView actual=label("",13,MUTED,false);add(content,actual,0,false);attachSoundControls(content);
        add(content,volumeCard(p),8,false);
        AlertDialog current=showDialog(new AlertDialog.Builder(this).setTitle("Громкость участника").setView(content).setPositiveButton("Закрыть",null));
        soundDialog=current;soundStatus=actual;refreshSoundStatus();
    }
    private void toggleMic() {
        if(voice==null || !voice.joined() || !visible)return;
        if(voice.wanted()) {voice.mic(false);paintVoice();return;}
        if(voice.pending())return;
        if(checkSelfPermission(android.Manifest.permission.RECORD_AUDIO)!=android.content.pm.PackageManager.PERMISSION_GRANTED) {
            // The permission dialog may pause the Activity, which ends the call.
            requestPermissions(new String[]{android.Manifest.permission.RECORD_AUDIO},MIC_PERMISSION);
            return;
        }
        voice.mic(true);paintVoice();
    }
    private void paintVoice() {
        if(voiceBar==null)return;
        VoiceNavigation.Call call=callNav.active();
        boolean active=call!=null && visible;
        boolean connected=active && voice!=null && voice.joined();
        voiceBar.setVisibility(active?View.VISIBLE:View.GONE);
        if(active) {
            String state=!connected?"Подключение…":voice.sending()?"Микрофон включён"
                    :voice.wanted()?"Включение микрофона…":voice.pending()?"Выключение микрофона…":"Микрофон выключен";
            voiceTitle.setText((connected?"●  Голос · ":"Голос · ")+call.name);
            voiceTitle.setTextColor(connected?GREEN:LAVENDER);
            voiceState.setTextColor(connected&&voice.sending()?GREEN:WHITE);
            String text=state+(connected?(voice.version()==2?" · HD 16 кГц":" · 8 кГц (совмест.)"):"");
            if(connected && !voice.warning().isEmpty())text+=" · "+voice.warning();
            boolean routeProblem=connected&&!voice.routes().problem.isEmpty();
            audioVoice.setText(routeProblem?"Звук !":"Звук");
            if(routeProblem)text+=" · Проверьте звук";
            voiceState.setText(text);
            micVoice.setEnabled(connected && (voice.wanted() || !voice.pending()));
            micVoice.setText(connected && voice.wanted()?"Выкл. микр.":"Вкл. микр.");
            buttonSurface(micVoice,connected && voice.wanted()?0xff354e42:SELECT,10);
            rosterVoice.setVisibility(callNav.showingCall()?View.GONE:View.VISIBLE);
        }
        if(joinVoice!=null)joinVoice.setVisibility(active?View.GONE:View.VISIBLE);
        for(java.util.Map.Entry<Long,Button> row:voiceRows.entrySet()){
            boolean chosen=active && call.channel==row.getKey();
            row.getValue().setSelected(chosen);
            buttonSurface(row.getValue(),chosen?SELECT:CARD,8);
        }
        if(voiceRoster!=null){
            boolean show=connected && callNav.showingCall();
            voiceRoster.setVisibility(show?View.VISIBLE:View.GONE);
            voiceRoster.removeAllViews();
            if(show){
                java.util.List<VoiceWire.Peer> peers=voice.peers();
                add(voiceRoster,label("УЧАСТНИКИ · "+peers.size(),12,LAVENDER,true),0,false);
                for(VoiceWire.Peer p:peers){
                    VoiceSettings.Level level=sound.level(p.id);
                    String detail=p.mic?"Микрофон включён":"Без микрофона";
                    if(p.id!=userId)detail+=" · "+(level.mute?"Приглушён":level.gain+"%");
                    LinearLayout member=memberRow(p.name,p.id,detail,p.mic);
                    if(p.id!=userId){
                        member.setFocusable(true);member.setOnClickListener(w->showParticipantVolume(p.id));
                        member.setContentDescription(p.name+", настройка локальной громкости");
                    }
                    add(voiceRoster,member,5,false);
                }
            }
        }
        refreshSoundStatus();
    }
    private void joinCall(){
        if(!visible || api==null || voice!=null)return;
        VoiceNavigation.Call call=callNav.begin();
        if(call==null)return;
        long cid=call.community,ch=call.channel,self=userId;
        Api conn=api;note("");paintVoice();
        worker.execute(()->{
            if(call.cancelled)return;
            try{
                Api.MediaTicket grant=conn.mediaTicket("communities/"+cid+"/channels/"+ch+"/voice-ticket");
                String ticket=grant.value;
                main.post(()->{
                    if(!callNav.isCurrent(call) || !visible || api!=conn)return;
                    android.media.AudioManager manager=getSystemService(android.media.AudioManager.class);
                    voiceFocus=new android.media.AudioFocusRequest.Builder(android.media.AudioManager.AUDIOFOCUS_GAIN_TRANSIENT)
                        .setAudioAttributes(new android.media.AudioAttributes.Builder()
                            .setUsage(android.media.AudioAttributes.USAGE_VOICE_COMMUNICATION)
                            .setContentType(android.media.AudioAttributes.CONTENT_TYPE_SPEECH).build())
                        .setOnAudioFocusChangeListener(change->{
                            if(change<0 && callNav.isCurrent(call)){exitVoice();note("Аудиоустройство занято. Войдите снова.");paintVoice();}
                        },main).build();
                    if(manager.requestAudioFocus(voiceFocus)!=android.media.AudioManager.AUDIOFOCUS_REQUEST_GRANTED){
                        exitVoice();note("Звук сейчас занят другим приложением.");paintVoice();return;
                    }
                    Runnable refresh=()->{if(callNav.isCurrent(call))paintVoice();};
                    voice=new VoiceSession(cid,ch,self,new VoiceSession.Events(){
                        public void changed(){
                            if(call.cancelled)return;
                            // Coalesce per-call UI work, never removing a newer call's callbacks.
                            main.removeCallbacks(refresh);main.post(refresh);
                        }
                        public void ended(String reason){main.post(()->{
                            if(!callNav.isCurrent(call))return;
                            exitVoice();paintVoice();
                            if("session".equals(reason)){login("Сеанс истёк. Войдите снова.");return;}
                            note("playback".equals(reason)?"Не удалось воспроизвести звук.":"Голос отключён. Можно войти снова.");
                        });}
                    },new VoiceAudio(manager,grant.version),sound,grant.version);
                    try{voice.connect(conn.origin,ticket);paintVoice();}
                    catch(RuntimeException e){exitVoice();paintVoice();note("Не удалось подключиться.");}
                });
            }catch(Exception e){main.post(()->{
                if(sessionLost(conn,e))return;
                if(!callNav.isCurrent(call) || !visible)return;
                exitVoice();paintVoice();
                if(e instanceof Api.Failure){
                    Api.Failure f=(Api.Failure)e;
                    if(f.status==409){note("Канал заполнен или вы уже подключены на другом устройстве.");return;}
                    if(f.status==429){note("Слишком много попыток. Подождите перед новым входом.");return;}
                }
                note("Не удалось войти в голос. Проверьте доступ к каналу и поддержку голоса на сервере.");
            });}
        });
    }
    private void exitVoice() {
        callNav.stop();
        VoiceSession current=voice;voice=null;if(current!=null)current.leave();
        if(voiceFocus!=null){
            getSystemService(android.media.AudioManager.class).abandonAudioFocusRequest(voiceFocus);voiceFocus=null;
        }
    }
    @Override public void onRequestPermissionsResult(int code,String[] permissions,int[] results){
        super.onRequestPermissionsResult(code,permissions,results);
        if(code==CAMERA_PERMISSION||code==SCREEN_PERMISSION){
            visualPermission=false;
            boolean granted=results.length>0&&results[0]==android.content.pm.PackageManager.PERMISSION_GRANTED;
            note(granted?"Разрешение получено. Нажмите кнопку запуска ещё раз.":"Без разрешения трансляция не начнётся.");
            return;
        }
        if(code==MIC_PERMISSION && group!=0){
            boolean ok=results.length>0 && results[0]==android.content.pm.PackageManager.PERMISSION_GRANTED;
            note(ok?"Разрешение получено. Если голос отключился, войдите снова. Для записи нажмите кнопку микрофона.":"Без разрешения можно слушать с выключенным микрофоном.");
            // A permission result is not consent to start or rejoin a call.
        }
    }
    private void showCode(String code) {
        if (!visible) return;
        showDialog(new AlertDialog.Builder(this).setTitle("Одноразовое приглашение")
                .setMessage("Код действует 24 часа. Передайте его только приглашённому участнику.\n\n"+code)
                .setPositiveButton("Скопировать",(d,i)->getSystemService(ClipboardManager.class)
                        .setPrimaryClip(ClipData.newPlainText("Takt",code)))
                .setNegativeButton("Закрыть",null));
    }
    private void chat(long id,String title) {
        channel = id;
        screen("# "+title,"К каналам",()->leaveText(()->channels(group,groupName)));
        messages = page;
        TextView privacy=label("TLS · текст хранится на сервере",11,MUTED,false);
        privacy.setContentDescription("Текст передаётся через TLS и хранится на сервере. Сквозного шифрования нет.");
        padded(privacy,14,5);add(root,privacy,0,false);
        LinearLayout row=box(LinearLayout.HORIZONTAL);row.setBackground(shape(SELECT));padded(row,7,5);
        compose = field("Написать в #"+title,InputType.TYPE_CLASS_TEXT | InputType.TYPE_TEXT_FLAG_MULTI_LINE
                | InputType.TYPE_TEXT_FLAG_CAP_SENTENCES | InputType.TYPE_TEXT_FLAG_NO_SUGGESTIONS);
        compose.setSingleLine(false);
        compose.setMaxLines(4);
        send = button("Отправить",true,this::post);
        send.setEnabled(false);
        compose.addTextChangedListener(new android.text.TextWatcher() {
            public void beforeTextChanged(CharSequence s,int start,int count,int after) {}
            public void onTextChanged(CharSequence s,int start,int before,int count) {}
            public void afterTextChanged(android.text.Editable s) {
                if (!sending && !draft.matches(s.toString())) {
                    blocked=false;
                    send.setText("Отправить");
                    send.setEnabled(ready && !busy);
                }
            }
        });
        add(row,compose,0,true);
        add(row,send,8,false);
        panel(root,row,9,3,false);
        View gap=new View(this);root.addView(gap,new LinearLayout.LayoutParams(1,px(8)));
        history();
    }
    private void schedule() {
        main.removeCallbacks(poll);
        if (visible && channel>0 && !busy) main.postDelayed(poll,Math.min(60000,5000L << Math.min(4,failures)));
    }
    private void history() {
        if (channel==0 || busy || !visible) return;
        send.setEnabled(false);
        request("communities/"+group+"/channels/"+channel+"/messages",null,r->{
            JSONArray list = r.getJSONArray("messages");
            int n = list.length();
            if(n>50) throw new java.io.IOException();
            long latest = n==0 ? 0 : list.getJSONObject(n-1).getLong("id");
            boolean bottom = messages.getHeight() <= scroll.getScrollY()+scroll.getHeight()+px(60);
            if(!ready || latest!=lastId || displayedMessages!=n){
                messages.removeAllViews();
                if(n==0){
                    LinearLayout empty=card(CARD);
                    add(empty,label("Начните разговор",18,WHITE,true),0,false);
                    add(empty,label("Напишите первое сообщение в этом канале.",14,MUTED,false),8,false);
                    add(messages,empty,12,false);
                }
                long prev=0,previousSender=0,previousTime=0;
                String previousDay="";LinearLayout groupBody=null;
                for(int i=0;i<n;i++){
                    JSONObject m=list.getJSONObject(i);long mid=m.getLong("id");
                    if(mid<=prev)throw new java.io.IOException();prev=mid;
                    long sender=m.getLong("senderId"),timestamp=m.getLong("createdAt");
                    Date date=new Date(timestamp*1000L);
                    String day=DateFormat.getDateInstance(DateFormat.MEDIUM).format(date);
                    boolean newDay=!day.equals(previousDay);
                    if(newDay){
                        TextView divider=label(day,12,MUTED,true);divider.setGravity(Gravity.CENTER);
                        divider.setBackground(shape(SIDE));padded(divider,12,6);add(messages,divider,12,false);
                    }
                    if(newDay || groupBody==null || sender!=previousSender || timestamp<previousTime || timestamp-previousTime>300){
                        String name=m.getString("username");
                        LinearLayout row=box(LinearLayout.HORIZONTAL);row.setGravity(Gravity.TOP);
                        row.addView(avatar(name,sender,36));
                        groupBody=box(LinearLayout.VERTICAL);
                        LinearLayout byline=box(LinearLayout.HORIZONTAL);
                        TextView author=label("@"+name,14,LAVENDER,true);author.setSingleLine(true);author.setEllipsize(android.text.TextUtils.TruncateAt.END);
                        add(byline,author,0,true);
                        add(byline,label(DateFormat.getTimeInstance(DateFormat.SHORT).format(date),11,MUTED,false),6,false);
                        add(groupBody,byline,0,false);add(row,groupBody,9,true);add(messages,row,14,false);
                    }
                    TextView body=label(m.getString("text"),15,WHITE,false);
                    body.setTextIsSelectable(true);
                    add(groupBody,body,5,false);
                    previousDay=day;previousSender=sender;previousTime=timestamp;
                }
                displayedMessages=n;
                if (bottom || !ready) {
                    ScrollView current = scroll;
                    current.post(()->current.fullScroll(View.FOCUS_DOWN));
                }
                lastId = latest;
            }
            failures=0;
            ready=true;
            send.setEnabled(!blocked);
            if (!blocked && send.getText().toString().equals("Отправить")) note("");
            schedule();
        },()->send.setEnabled(ready && !blocked));
    }
    private void post() {
        if (busy || !ready || sending) return;
        String text = compose.getText().toString().replace("\r\n","\n");
        if (blocked && draft.matches(text)) { note("Измените текст для новой отправки."); return; }
        if (!Protocol.validText(text)) {note("Введите от 1 до 500 символов без управляющих знаков.");return;}
        main.removeCallbacks(poll);
        sending=true;
        compose.setEnabled(false);
        send.setEnabled(false);
        send.setText("Отправка…");
        request("action",object("action","message.send","communityId",group,"channelId",channel,
                "text",text,"clientNonce",draft.nonceFor(text)),r->{
            JSONObject m = r.getJSONObject("message");
            if (r.getLong("communityId")!=group || r.getLong("channelId")!=channel
                    || m.getLong("senderId")!=userId || !text.equals(m.getString("text"))
                    || m.getLong("id")<=0) throw new java.io.IOException();
            sending=false;
            draft.clear();
            compose.setText("");
            compose.setEnabled(true);
            send.setText("Отправить");
            send.setEnabled(true);
            note("");
            scroll.fullScroll(View.FOCUS_DOWN);
            history();
        },()->{
            sending=false;
            compose.setEnabled(true);
            send.setEnabled(!blocked);
            send.setText(blocked ? "Изменить" : "Повторить");
        });
    }

    private interface Result { void accept(JSONObject object) throws Exception; }

    private void request(String path,JSONObject data,Result ok,Runnable failed) {
        if (busy || api==null) return;
        busy=true;
        int ticket = generation;
        Api connection = api;
        boolean read = path.endsWith("/messages");
        if (!read || !ready) note("Загрузка…");
        worker.execute(()->{
            try {
                JSONObject result = connection.call(path,data);
                main.post(()->{
                    if (ticket!=generation) return;
                    busy=false;
                    if (!read) note("");
                    try { ok.accept(result); }
                    catch (Exception e) { if (ticket==generation) report(e,failed); }
                });
            } catch (Exception e) {
                main.post(()->{
                    if(sessionLost(connection,e))return;
                    if (ticket!=generation) return;
                    busy=false;
                    report(e,failed);
                });
            }
        });
    }
    private boolean sessionLost(Api connection,Exception failure){
        if(connection==api && userId!=0 && failure instanceof Api.Failure && ((Api.Failure)failure).status==401){
            // A text request can complete after a navigation change. A revoked account
            // still ends the call if it belonged to this login session.
            login("Сеанс завершён. Войдите снова.");return true;
        }
        return false;
    }
    private void report(Exception e,Runnable failed) {
        Api.Failure f = e instanceof Api.Failure ? (Api.Failure)e : null;
        int code = f==null ? 0 : f.status;
        if (code==401 && userId!=0) {login("Сеанс завершён. Войдите снова.");return;}
        if(callNav.active()!=null && (code==404 || code==403)){exitVoice();paintVoice();}
        if (channel!=0 && (code==404 || code==403)) {
            home();
            Toast.makeText(this,"Доступ к чату закрыт.",Toast.LENGTH_LONG).show();
            return;
        }
        String problem;
        if (e instanceof javax.net.ssl.SSLException) problem="Проверьте сертификат сервера и поддержку TLS 1.3.";
        else if (code==401) problem="Проверьте имя и пароль.";
        else if (code==429) problem="Слишком много запросов. Подождите "+("limited".equals(f.code)?"15 минут.":"минуту.");
        else if (code==409 && sending) {
            blocked=true;
            problem="Повтор отклонён. Проверьте историю и измените текст для новой отправки.";
        } else if (code==409) problem="Имя занято или действие уже выполнено.";
        else if (code==403 || code==404) problem="Доступ закрыт или запись удалена.";
        else if (code==400 || code==413) problem="Проверьте введённые данные.";
        else if (sending) problem="Отправка не подтверждена. Проверьте историю перед повтором.";
        else problem="Сервер недоступен. Проверьте адрес и сеть.";
        if (channel!=0) failures=code==429 ? 4 : Math.min(failures+1,4);
        if (failed!=null) failed.run();
        note(problem);
        schedule();
    }
    @Override protected void onResume() {
        super.onResume();
        visible=true;paintVisual();
        if(social==SocialPane.DM&&!busy)dmHistory(0);
        if(social==SocialPane.FRIENDS)main.post(visibleAvatars);
        if (channel!=0 && !busy) {
            if (failures>0) schedule(); else history();
        }
    }
    @Override public void onWindowFocusChanged(boolean focus){
        super.onWindowFocusChanged(focus);
        MediaSession ms=visual;
        if(!focus&&ms!=null&&ms.desktopBusy()){
            ms.stopDesktop();clearRemoteTarget();paintVisual();
        }
    }
    @Override protected void onPause() {
        visible=false;main.removeCallbacks(dmPoll);main.removeCallbacks(visibleAvatars);
        if(visual!=null){visual.watch(0);stopCamera();}
        clearImage();main.removeCallbacks(visualTick);
        if(screenConsent==null&&!visualPermission&&!ProjectionService.sharing(visual))exitVisual();
        saveSoundNow();exitVoice();paintVoice();
        main.removeCallbacks(poll);
        dismissDialog();
        super.onPause();
    }
    private void leaveText(Runnable next){
        if(channel==0){next.run();return;}
        if(sending){note("Дождитесь подтверждения отправки.");return;}
        if(compose.length()>0){
            int previous=generation;
            showDialog(new AlertDialog.Builder(this).setMessage("Удалить черновик и выйти из чата?")
                    .setPositiveButton("Выйти",(d,i)->{if(previous==generation)next.run();})
                    .setNegativeButton("Остаться",null));
        } else next.run();
    }
    @Override public void onBackPressed() {
        if(social!=SocialPane.NONE&&socialBack!=null){socialBack.run();return;}
        if(channel!=0)leaveText(()->channels(group,groupName));
        else if(callNav.showingVoice())channels(group,groupName);
        else if(group!=0)home();
        else super.onBackPressed();
    }
    @Override protected void onDestroy() {
        saveSoundNow();exitVisual();exitVoice();dismissDialog();resetSocial();
        generation++;
        main.removeCallbacksAndMessages(null);
        worker.shutdownNow();
        api=null;
        draft.clear();
        super.onDestroy();
    }
}
