package app.takt.mobile;

import android.app.Activity;
import android.app.AlertDialog;
import android.content.ClipData;
import android.content.ClipboardManager;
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
    private static final int BG = 0xff11191c, CARD = 0xff202d31, MINT = 0xff72e4c2,
            WHITE = 0xfff1f8f7, MUTED = 0xffafc3c3, ERROR = 0xffffaf99;
    private final Handler main = new Handler(Looper.getMainLooper());
    private final ExecutorService worker = Executors.newSingleThreadExecutor();
    private final Protocol.Draft draft = new Protocol.Draft();
    private final Runnable poll = this::history;
    private LinearLayout root, page, messages;
    private ScrollView scroll;
    private EditText compose;
    private TextView status;
    private Button send;
    private Api api;
    private boolean busy, visible, sending, ready, blocked;
    private int generation, failures;
    private long userId, group, channel, lastId;
    private String username, groupName;
    private AlertDialog invite;
    private final VoiceNavigation callNav = new VoiceNavigation();
    private VoiceSession voice;
    private LinearLayout voiceBar;
    private Button joinVoice, micVoice, rosterVoice;
    private TextView voiceTitle, voiceState, voiceRoster;
    private android.media.AudioFocusRequest voiceFocus;
    private static final int MIC_PERMISSION = 201;

    private int px(int n) { return Math.round(n * getResources().getDisplayMetrics().density); }
    private GradientDrawable shape(int color) {
        GradientDrawable d = new GradientDrawable();
        d.setColor(color);
        d.setCornerRadius(px(16));
        return d;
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
        b.setTextColor(primary ? BG : WHITE);
        b.setMinHeight(px(48));
        b.setBackground(shape(primary ? MINT : CARD));
        b.setPadding(px(14), px(10), px(14), px(10));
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
        e.setBackground(shape(CARD));
        e.setPadding(px(14),px(14),px(14),px(14));
        return e;
    }
    @Override protected void onCreate(Bundle state) {
        super.onCreate(state);
        getWindow().addFlags(WindowManager.LayoutParams.FLAG_SECURE);
        root = box(LinearLayout.VERTICAL);
        root.setBackgroundColor(BG);
        root.setOnApplyWindowInsetsListener((v,i) -> {
            if (android.os.Build.VERSION.SDK_INT >= 35) {
                android.graphics.Insets bars = i.getInsets(android.view.WindowInsets.Type.systemBars()
                        | android.view.WindowInsets.Type.ime() | android.view.WindowInsets.Type.displayCutout());
                v.setPadding(px(16)+bars.left, px(8)+bars.top, px(16)+bars.right, px(10)+bars.bottom);
            } else v.setPadding(px(16),px(8),px(16),px(10));
            return i;
        });
        setContentView(root);
        login("");
    }
    private void screen(String title,String action,Runnable run) {screen(title,action,run,0,"");}
    private void screen(String title, String action, Runnable run,long shownVoice,String voiceName) {
        if(callNav.navigate(group,shownVoice,voiceName)) exitVoice();
        generation++;
        busy = sending = ready = blocked = false;
        lastId = failures = 0;
        draft.clear();
        main.removeCallbacks(poll);
        compose = null;
        messages = null;
        joinVoice=null;voiceRoster=null;
        root.removeAllViews();
        LinearLayout header = box(LinearLayout.HORIZONTAL);
        TextView brand = label("Takt",25,MINT,true);
        add(header,brand,0,true);
        if (run != null) add(header,button(action,false,run),8,false);
        add(root,header,0,false);
        TextView heading = label(title,22,WHITE,true);
        heading.setMaxLines(2);
        heading.setEllipsize(android.text.TextUtils.TruncateAt.END);
        add(root,heading,12,false);
        addVoiceBar();
        status = label("",14,ERROR,false);
        status.setAccessibilityLiveRegion(View.ACCESSIBILITY_LIVE_REGION_POLITE);
        status.setVisibility(View.GONE);
        add(root,status,6,false);
        scroll = new ScrollView(this);
        page = box(LinearLayout.VERTICAL);
        page.setGravity(Gravity.TOP);
        page.setPadding(0,0,0,px(12));
        scroll.addView(page);
        add(root,scroll,6,true);
        paintVoice();
    }
    private void note(String text) {
        status.setText(text);
        status.setVisibility(text.isEmpty() ? View.GONE : View.VISIBLE);
    }
    private void login(String reason) {
        exitVoice();
        String previous = api == null ? Protocol.DEFAULT_ORIGIN : api.origin;
        api = null;
        group = channel = userId = 0;
        username = "";
        screen("Вход в Takt",null,null);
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
                    userId = actor.getLong("id"); username = actor.getString("username");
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
        new AlertDialog.Builder(this).setTitle("Выйти из Takt?")
                .setMessage("При выходе локальные черновики удаляются. Если сервер недоступен, можно забыть сеанс только на телефоне.")
                .setPositiveButton("Выйти",(d,i)->request("logout",object(),r->login(""),null))
                .setNegativeButton("Отмена",null)
                .setNeutralButton("Забыть локально",(d,i)->login("Сеанс на сервере остаётся действительным.")).show();
    }
    private void home() {
        channel = group = 0;
        screen("Сообщества","Выйти",this::logout);
        add(page,label("@"+username+"  ·  "+api.origin,14,MUTED,false),6,false);
        add(page,button("Обновить список",false,this::home),12,false);
        LinearLayout groups = box(LinearLayout.VERTICAL);
        add(page,groups,4,false);
        EditText name = field("Название сообщества",InputType.TYPE_CLASS_TEXT);
        add(page,name,24,false);
        add(page,button("Создать сообщество",true,()->changeGroup("community.create","name",name)),8,false);
        EditText code = field("Код приглашения",InputType.TYPE_CLASS_TEXT | InputType.TYPE_TEXT_FLAG_NO_SUGGESTIONS);
        add(page,code,20,false);
        add(page,button("Вступить по коду",false,()->changeGroup("invite.accept","code",code)),8,false);
        request("communities",null,r->{
            JSONArray all = r.getJSONArray("communities");
            if (all.length()==0) add(groups,label("Пока нет сообществ",16,MUTED,false),14,false);
            for (int i=0;i<all.length();i++) {
                JSONObject item = all.getJSONObject(i);
                long id = item.getLong("id");
                String title = item.getString("name");
                add(groups,button(title,false,()->channels(id,title)),8,false);
            }
        },null);
    }
    private void changeGroup(String action,String key,EditText input) {
        String value = input.getText().toString().trim();
        if (value.isEmpty()) {note("Заполните поле.");return;}
        request("action",object("action",action,key,value),r->channels(r.getLong("communityId"),"Каналы"),null);
    }
    private void channels(long id,String title) {
        channel = 0; group = id; groupName = title;
        screen(title,"К списку",this::home);
        add(page,button("Обновить каналы",false,()->channels(id,groupName)),8,false);
        request("communities/"+id,null,r->{
            if (r.getLong("id") != id) throw new java.io.IOException();
            groupName = r.getString("name");
            boolean member = false;
            JSONArray members = r.getJSONArray("members");
            for(int i=0;i<members.length();i++) if(members.getJSONObject(i).getLong("id")==userId) member=true;
            add(page,label(groupName+"  ·  Участников "+members.length(),15,MUTED,false),16,false);
            if (!member) add(page,label("Чат доступен участникам сообщества.",15,MUTED,false),12,false);
            JSONArray list = r.getJSONArray("channels");
            VoiceNavigation.Call call=callNav.active();
            boolean callAllowed=call==null;
            for(int i=0;i<list.length();i++) {
                JSONObject ch = list.getJSONObject(i);
                long cid = ch.getLong("id");
                String name = ch.getString("name");
                if (!"text".equals(ch.getString("kind"))) {
                    if(member && "voice".equals(ch.getString("kind")) && call!=null && call.channel==cid)
                        callAllowed=true;
                    if(member && "voice".equals(ch.getString("kind")))
                        add(page,button("Голос · "+name,false,()->voiceRoom(cid,name)),10,false);
                    else add(page,label("Голос · "+name,16,MUTED,false),12,false);
                } else if(member) add(page,button("#  "+name,false,()->chat(cid,name)),10,false);
                else add(page,label("#  "+name,16,WHITE,false),12,false);
            }
            if(!callAllowed){exitVoice();paintVoice();note("Доступ к голосовому каналу закрыт.");}
            String role = r.getString("role");
            if (role.equals("moderator") || role.equals("owner") || role.equals("admin")) {
                EditText name = field("Название канала",InputType.TYPE_CLASS_TEXT);
                add(page,name,26,false);
                add(page,button("Создать текстовый канал",true,()->request("action",
                        object("action","channel.create","name",name.getText().toString().trim(),
                                "kind","text","communityId",id),v->channels(id,groupName),null)),8,false);
                add(page,button("Создать голосовой канал",false,()->request("action",
                        object("action","channel.create","name",name.getText().toString().trim(),
                                "kind","voice","communityId",id),v->channels(id,groupName),null)),8,false);
                add(page,button("Создать приглашение",false,()->request("action",
                        object("action","invite.create","communityId",id),v->showCode(v.getString("code")),null)),10,false);
            }
        },null);
    }
    private void addVoiceBar() {
        // The controls are outside the scrolling chat/catalog, including when a keyboard is open.
        voiceBar=box(LinearLayout.VERTICAL);
        voiceBar.setBackground(shape(CARD));
        voiceBar.setPadding(px(8),px(5),px(8),px(5));
        voiceTitle=label("",14,MINT,true);
        voiceTitle.setSingleLine(true);
        voiceTitle.setEllipsize(android.text.TextUtils.TruncateAt.END);
        add(voiceBar,voiceTitle,0,false);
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
        add(row,button("Покинуть",false,()->{exitVoice();paintVoice();}),4,true);
        add(voiceBar,row,3,false);
        add(root,voiceBar,6,false);
    }
    private void voiceRoom(long id,String name) {
        channel=0;
        screen("Голос · "+name,"К каналам",()->channels(group,groupName),id,name);
        add(page,label("Вход без микрофона. Во время звонка можно читать и писать в чатах этого сообщества. При уходе из приложения связь отключится. Сервер передаёт голос; сквозного шифрования нет.",14,MUTED,false),10,false);
        joinVoice=button("Войти без микрофона",true,this::joinCall);
        add(page,joinVoice,16,false);
        voiceRoster=label("",17,WHITE,false);add(page,voiceRoster,16,false);
        paintVoice();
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
            voiceTitle.setText("Голос · "+call.name);
            String text=state;
            if(connected && !voice.warning().isEmpty())text+=" · "+voice.warning();
            voiceState.setText(text);
            micVoice.setEnabled(connected && (voice.wanted() || !voice.pending()));
            micVoice.setText(connected && voice.wanted()?"Выкл. микрофон":"Вкл. микрофон");
            rosterVoice.setVisibility(callNav.showingCall()?View.GONE:View.VISIBLE);
        }
        if(joinVoice!=null)joinVoice.setVisibility(active?View.GONE:View.VISIBLE);
        if(voiceRoster!=null) {
            StringBuilder lines=new StringBuilder();
            if(connected && callNav.showingCall()) {
                java.util.List<VoiceWire.Peer> peers=voice.peers();
                lines.append("Участники: ").append(peers.size());
                for(VoiceWire.Peer p:peers)lines.append("\n@").append(p.name)
                    .append(p.id==userId?" (вы)":"").append(p.mic?" · микрофон включён":" · без микрофона");
            }
            voiceRoster.setText(lines);
        }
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
                JSONObject grant=conn.call("communities/"+cid+"/channels/"+ch+"/voice-ticket",object());
                String ticket=grant.getString("ticket");
                if(VoiceWire.number(grant,"expiresIn",15,15)!=15 || !ticket.matches("[A-Za-z0-9_-]{43}"))throw new java.io.IOException();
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
                    });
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
        if(code==MIC_PERMISSION && group!=0){
            boolean ok=results.length>0 && results[0]==android.content.pm.PackageManager.PERMISSION_GRANTED;
            note(ok?"Разрешение получено. Если голос отключился, войдите снова. Для записи нажмите кнопку микрофона.":"Без разрешения можно слушать с выключенным микрофоном.");
            // A permission result is not consent to start or rejoin a call.
        }
    }
    private void showCode(String code) {
        if (!visible) return;
        invite = new AlertDialog.Builder(this).setTitle("Одноразовое приглашение")
                .setMessage("Код действует 24 часа. Передайте его только приглашённому участнику.\n\n"+code)
                .setPositiveButton("Скопировать",(d,i)->getSystemService(ClipboardManager.class)
                        .setPrimaryClip(ClipData.newPlainText("Takt",code)))
                .setNegativeButton("Закрыть",null).show();
    }
    private void chat(long id,String title) {
        channel = id;
        screen("# "+title,"К каналам",()->leaveText(()->channels(group,groupName)));
        messages = page;
        add(root,label("TLS при передаче. Сервер хранит читаемый текст. Сквозного шифрования нет.",13,MUTED,false),4,false);
        LinearLayout row = box(LinearLayout.HORIZONTAL);
        compose = field("Сообщение",InputType.TYPE_CLASS_TEXT | InputType.TYPE_TEXT_FLAG_MULTI_LINE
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
        add(root,row,10,false);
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
            if (!ready || latest != lastId || (n>0 && n!=messages.getChildCount())) {
                messages.removeAllViews();
                if (n==0) add(messages,label("Напишите первое сообщение",15,MUTED,false),16,false);
                long prev = 0;
                for(int i=0;i<n;i++) {
                    JSONObject m = list.getJSONObject(i);
                    long mid = m.getLong("id");
                    if (mid<=prev) throw new java.io.IOException();
                    prev=mid;
                    boolean mine = m.getLong("senderId")==userId;
                    LinearLayout bubble = box(LinearLayout.VERTICAL);
                    bubble.setBackground(shape(mine ? 0xff17453e : CARD));
                    bubble.setPadding(px(13),px(10),px(13),px(12));
                    String time = DateFormat.getDateTimeInstance(DateFormat.SHORT, DateFormat.SHORT)
                            .format(new Date(m.getLong("createdAt")*1000L));
                    add(bubble,label("@"+m.getString("username")+"  ·  "+time,13,MINT,true),0,false);
                    add(bubble,label(m.getString("text"),16,WHITE,false),5,false);
                    add(messages,bubble,8,false);
                }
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
        visible=true;
        if (channel!=0 && !busy) {
            if (failures>0) schedule(); else history();
        }
    }
    @Override protected void onPause() {
        visible=false;
        exitVoice();paintVoice();
        main.removeCallbacks(poll);
        if (invite!=null) {invite.dismiss(); invite=null;}
        super.onPause();
    }
    private void leaveText(Runnable next){
        if(channel==0){next.run();return;}
        if(sending){note("Дождитесь подтверждения отправки.");return;}
        if(compose.length()>0){
            int previous=generation;
            new AlertDialog.Builder(this).setMessage("Удалить черновик и выйти из чата?")
                    .setPositiveButton("Выйти",(d,i)->{if(previous==generation)next.run();})
                    .setNegativeButton("Остаться",null).show();
        } else next.run();
    }
    @Override public void onBackPressed() {
        if(channel!=0)leaveText(()->channels(group,groupName));
        else if(callNav.showingVoice())channels(group,groupName);
        else if(group!=0)home();
        else super.onBackPressed();
    }
    @Override protected void onDestroy() {
        exitVoice();
        generation++;
        main.removeCallbacksAndMessages(null);
        worker.shutdownNow();
        api=null;
        draft.clear();
        super.onDestroy();
    }
}
