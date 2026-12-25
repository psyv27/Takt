package app.takt.mobile;

import java.nio.ByteBuffer;
import java.util.*;
import java.util.concurrent.ScheduledThreadPoolExecutor;
import java.util.concurrent.TimeUnit;
import okhttp3.*;
import okio.ByteString;
import org.json.*;

/** Independent authenticated visual connection; never opens camera, screen or microphone by itself. */
final class MediaSession extends WebSocketListener {
    static final String SUB="takt.media.jpeg.v1",SUB_V2="takt.media.jpeg.v2",SUB_V3="takt.media.jpeg.control.v3";
    static String sub(int version){if(version==1)return SUB;if(version==2)return SUB_V2;if(version==3)return SUB_V3;throw new IllegalArgumentException();}
    static final class Stream {
        final long id,owner,controller;final String kind;final int w,h,fps;final boolean control,desktopCapable,desktopArmed;final long desktopController;final VisualProfile profile;
        Stream(long id,long owner,String kind,int w,int h,int fps,boolean control,long controller){this(id,owner,kind,w,h,fps,control,controller,VisualProfile.LEGACY);}
        Stream(long id,long owner,String kind,int w,int h,int fps,boolean control,long controller,VisualProfile profile){
            this(id,owner,kind,w,h,fps,control,controller,profile,false,0,false);
        }
        Stream(long id,long owner,String kind,int w,int h,int fps,boolean control,long controller,VisualProfile profile,
               boolean desktopCapable,long desktopController,boolean desktopArmed){
            this.id=id;this.owner=owner;this.kind=kind;this.w=w;this.h=h;this.fps=fps;this.control=control;this.controller=controller;this.profile=profile;
            this.desktopCapable=desktopCapable;this.desktopController=desktopController;this.desktopArmed=desktopArmed;
        }
    }
    interface Events {void changed();void ended(String reason);}
    interface Start {void ready(Stream s);void failed(String reason);}
    private static final OkHttpClient HTTP=new OkHttpClient.Builder()
        .connectionSpecs(Collections.singletonList(new ConnectionSpec.Builder(ConnectionSpec.RESTRICTED_TLS)
            .tlsVersions(TlsVersion.TLS_1_3).build()))
        .followRedirects(false).followSslRedirects(false).retryOnConnectionFailure(false)
        .connectTimeout(6,TimeUnit.SECONDS).writeTimeout(5,TimeUnit.SECONDS).minWebSocketMessageToCompress(Long.MAX_VALUE).build();
    private final long group,channel,self;private final int version;private final Events events;private final WebSocket.Factory sockets;
    private final ScheduledThreadPoolExecutor clock=new ScheduledThreadPoolExecutor(1);
    private WebSocket socket;private boolean ready,closed;
    private Map<Long,String> names=Collections.emptyMap();
    private List<Stream> streams=Collections.emptyList();
    private Stream own,pendingStart;
    private Start startCallback;
    private long watched,watchPending,rxSeq=-1,txSeq,grant,grantStream,grantUntil,pointerSeq,lastPointer,requestUntil,stopping;
    private boolean grantRequested;
    private final DesktopControl desktop=new DesktopControl();
    private long lastViewerFrame;
    private long lastRx,deadline,nextTx,lastBudget;
    private double budget=49152+9;
    private long sent,dropped,lastFrameNotice;
    private String note="";
    private VisualImage.Frame latest;
    MediaSession(long group,long channel,long self,Events events){this(group,channel,self,events,HTTP,1);}
    MediaSession(long group,long channel,long self,Events events,int version){this(group,channel,self,events,HTTP,version);}
    MediaSession(long group,long channel,long self,Events events,WebSocket.Factory sockets){this(group,channel,self,events,sockets,1);}
    MediaSession(long group,long channel,long self,Events events,WebSocket.Factory sockets,int version){
        sub(version);this.group=group;this.channel=channel;this.self=self;this.events=events;this.sockets=sockets;this.version=version;
        clock.setExecuteExistingDelayedTasksAfterShutdownPolicy(false);clock.setContinueExistingPeriodicTasksAfterShutdownPolicy(false);
    }
    private static long now(){return TimeUnit.NANOSECONDS.toMillis(System.nanoTime());}
    static Request request(String origin,long group,long channel,String ticket){return request(origin,group,channel,ticket,1);}
    static Request request(String origin,long group,long channel,String ticket,int version){
        if(group<=0||group>VoiceWire.MAX_ID||channel<=0||channel>VoiceWire.MAX_ID||
            ticket==null||!ticket.matches("[A-Za-z0-9_-]{43}"))throw new IllegalArgumentException();
        String canonical=Protocol.origin(origin);
        return new Request.Builder().url("wss"+canonical.substring(5)+"/api/communities/"+group+"/channels/"+channel+"/media")
            .header("Authorization","TaktMedia "+ticket).header("Origin",canonical).header("X-Takt","1")
            .header("Sec-WebSocket-Protocol",sub(version)).build();
    }
    synchronized void connect(String origin,String ticket){
        if(closed||socket!=null)return;
        lastRx=lastBudget=now();socket=sockets.newWebSocket(request(origin,group,channel,ticket,version),this);
        clock.scheduleAtFixedRate(this::tick,1,1,TimeUnit.SECONDS);
    }
    private synchronized void tick(){
        if(closed)return;
        long n=now();
        if(n-lastRx>(ready?45000:10000)||deadline!=0&&n>deadline){close("timeout");return;}
        if(grantRequested&&n>=requestUntil){grantRequested=false;note="Запрос указателя истёк.";events.changed();}
        if(desktop.expiredPending(n)){note="Время запроса управления истекло.";stopDesktop();}
        if(desktop.expiredGrant(n)){revokeDesktopLocal();note="Время управления истекло.";events.changed();}
        if(grant!=0&&n>=grantUntil){clearGrant();note="Разрешение на указатель истекло.";events.changed();}
    }
    @Override public synchronized void onOpen(WebSocket ws,Response response){
        if(closed||!sub(version).equals(response.header("Sec-WebSocket-Protocol"))||response.header("Sec-WebSocket-Extensions")!=null){
            close("protocol");ws.cancel();
        }
    }
    private static long n(JSONObject j,String k,long lo,long hi)throws JSONException{return VoiceWire.number(j,k,lo,hi);}
    private static boolean bool(JSONObject j,String k)throws JSONException{
        Object v=j.get(k);if(!(v instanceof Boolean))throw new JSONException("boolean");return (Boolean)v;
    }
    private static void shape(JSONObject j,String... keys)throws JSONException{
        if(j.length()!=keys.length)throw new JSONException("desktop fields");
        for(String key:keys)if(!j.has(key))throw new JSONException("desktop field");
    }
    private static boolean reason(JSONObject j,boolean denied)throws JSONException{
        String value=j.getString("reason");
        return denied?Arrays.asList("declined","expired","unwatch","stopped","left","access").contains(value):
                Arrays.asList("controller","owner","expired","unwatch","stopped","left","access","unarmed","limited").contains(value);
    }
    private void roster(JSONObject j)throws JSONException{
        JSONArray people=j.getJSONArray("participants"),list=j.getJSONArray("streams");
        if(people.length()<1||people.length()>8||list.length()>2)throw new JSONException("roster");
        Map<Long,String> next=new LinkedHashMap<>();long last=0;
        for(int i=0;i<people.length();i++){
            JSONObject p=people.getJSONObject(i);long id=n(p,"userId",1,VoiceWire.MAX_ID);
            String name=p.getString("username");if(id<=last||!name.matches("[A-Za-z0-9_]{3,32}"))throw new JSONException("peer");
            next.put(id,name);last=id;
        }
        if(!next.containsKey(self))throw new JSONException("self");
        List<Stream> current=new ArrayList<>();Set<Long> ids=new HashSet<>(),owners=new HashSet<>();
        int screens=0;
        for(int i=0;i<list.length();i++){
            JSONObject s=list.getJSONObject(i);long id=n(s,"streamId",1,VoiceWire.U32),owner=n(s,"ownerId",1,VoiceWire.MAX_ID);
            long controller=n(s,"controllerId",0,VoiceWire.MAX_ID);
            String kind=s.getString("kind");VisualProfile profile=version>=2?VisualProfile.parse(s.getString("profile")):VisualProfile.LEGACY;
            int w=(int)n(s,"width",1,profile.side),h=(int)n(s,"height",1,profile.side),fps=(int)n(s,"fps",1,profile.fps);
            boolean control=bool(s,"controlCapable");
            boolean desktopCapable=version==3&&bool(s,"desktopCapable"),desktopArmed=version==3&&bool(s,"desktopArmed");
            long desktopController=version==3?n(s,"desktopControllerId",0,VoiceWire.MAX_ID):0;
            if(desktopCapable&&(!control||!"screen".equals(kind)||owner==self)||
                    desktopController!=0&&(!desktopCapable||desktopController==owner||!next.containsKey(desktopController)||controller!=0)||
                    desktopArmed&&desktopController==0)throw new JSONException("desktop scope");
            if(!profile.allows(kind,w,h,fps)||!ids.add(id)||!owners.add(owner)||!next.containsKey(owner)
                ||(!"screen".equals(kind)&&!"camera".equals(kind))||("camera".equals(kind)&&control)
                ||controller!=0&&(!control||controller==owner||!next.containsKey(controller))||owner==self&&control)throw new JSONException("stream");
            if("screen".equals(kind)&&++screens>1)throw new JSONException("screen");
            current.add(new Stream(id,owner,kind,w,h,fps,control,controller,profile,desktopCapable,desktopController,desktopArmed));
        }
        names=Collections.unmodifiableMap(next);streams=Collections.unmodifiableList(current);
        if(watched!=0&&find(watched)==null){watched=0;rxSeq=-1;latest=null;lastViewerFrame=0;clearGrant();desktop.clear();}
        if(grant!=0){Stream stream=find(grantStream);if(stream==null||stream.controller!=self)clearGrant();}
        if(desktop.pendingStream!=0){
            Stream waiting=find(desktop.pendingStream);
            if(waiting==null||!waiting.desktopCapable||waiting.owner!=desktop.pendingOwner||waiting.controller!=0||
                    waiting.desktopController!=0&&waiting.desktopController!=self)desktop.clearPending();
        }
        if(desktop.grant!=0){
            Stream active=find(desktop.stream);
            if(active==null||!active.desktopCapable||active.owner!=desktop.owner||active.desktopController!=self||
                    active.controller!=0||desktop.armed&&!active.desktopArmed){desktop.clear();note="Удалённое управление прекращено.";}
        }
        if(own!=null&&find(own.id)==null){own=null;note="Трансляция завершена.";events.changed();}
    }
    @Override public synchronized void onMessage(WebSocket ws,String text){
        if(closed)return;
        if(text.length()>8192){close("protocol");return;}
        try{
            JSONObject j=new JSONObject(text);String type=j.getString("type");
            if(type.equals("ping")&&ready)send(Api.object("type","pong","n",n(j,"n",0,VoiceWire.U32)));
            else if(type.equals("ready")&&!ready){
                if(n(j,"version",version,version)!=version||n(j,"communityId",1,VoiceWire.MAX_ID)!=group||
                    n(j,"channelId",1,VoiceWire.MAX_ID)!=channel||n(j,"selfId",1,VoiceWire.MAX_ID)!=self||
                    !j.getString("codec").equals(version>=2?"jpeg2":"jpeg1"))throw new JSONException("scope");
                roster(j);ready=true;events.changed();
            }else if(!ready)throw new JSONException("ready");
            else if(type.equals("roster")){roster(j);events.changed();}
            else if(type.equals("started")){
                long id=n(j,"streamId",1,VoiceWire.U32);
                Stream p=pendingStart;
                if(p==null||!j.getString("kind").equals(p.kind)||n(j,"width",1,p.profile.side)!=p.w||
                    n(j,"height",1,p.profile.side)!=p.h||n(j,"fps",1,p.profile.fps)!=p.fps||
                    version>=2&&VisualProfile.parse(j.getString("profile"))!=p.profile||
                    version==3&&bool(j,"desktopCapable"))throw new JSONException("start");
                own=new Stream(id,self,p.kind,p.w,p.h,p.fps,false,0,p.profile);txSeq=0;nextTx=0;
                sent=dropped=0;lastBudget=now();budget=p.profile.bytes+9;
                pendingStart=null;deadline=0;Start cb=startCallback;startCallback=null;
                if(cb!=null)cb.ready(own);events.changed();
            }else if(type.equals("stopped")){
                long id=n(j,"streamId",1,VoiceWire.U32);
                if(own!=null&&own.id==id)own=null;if(stopping==id)stopping=0;deadline=0;events.changed();
            }else if(type.equals("watching")){
                long id=n(j,"streamId",1,VoiceWire.U32);boolean enabled=bool(j,"enabled");
                if(enabled&&watchPending==id&&find(id)!=null){watched=id;rxSeq=-1;latest=null;lastViewerFrame=0;watchPending=0;}
                if(!enabled&&watched==id){watched=0;rxSeq=-1;latest=null;lastViewerFrame=0;desktop.clear();clearGrant();grantRequested=false;}
                deadline=0;events.changed();
            }else if(type.equals("error")){
                note="Видео: "+j.optString("code","unavailable").replaceAll("[^a-z_]","");
                if(pendingStart!=null){Start cb=startCallback;startCallback=null;pendingStart=null;if(cb!=null)cb.failed(note);}
                watchPending=0;grantRequested=false;boolean wasPending=desktop.pendingStream!=0;revokeDesktopLocal();deadline=0;if(wasPending)watch(0);events.changed();
            }else if(version==3&&type.equals("desktop.pending")){
                shape(j,"type","streamId","requestId");
                long id=n(j,"streamId",1,VoiceWire.U32),rid=n(j,"requestId",1,VoiceWire.U32);
                if(desktop.pending(id,rid,now())){note="Запрос управления отправлен владельцу экрана.";events.changed();}
            }else if(version==3&&type.equals("desktop.granted")){
                shape(j,"type","streamId","requestId","grantId","ownerId","controllerId","expiresIn");
                long id=n(j,"streamId",1,VoiceWire.U32),rid=n(j,"requestId",1,VoiceWire.U32),
                    gid=n(j,"grantId",1,VoiceWire.U32),owner=n(j,"ownerId",1,VoiceWire.MAX_ID);
                if(n(j,"controllerId",1,VoiceWire.MAX_ID)!=self||n(j,"expiresIn",60,60)!=60)throw new JSONException("desktop grant");
                Stream current=find(id);
                if(current==null||!current.desktopCapable||current.owner!=owner||id!=watched||grant!=0||
                        !desktop.grant(id,rid,owner,gid,now())){
                    send(Api.object("type","desktop.revoke","streamId",id,"grantId",gid));return;
                }
                note="Владелец разрешил управление. Ожидается его явное включение.";events.changed();
            }else if(version==3&&type.equals("desktop.armed")){
                shape(j,"type","streamId","grantId","ownerId","controllerId","expiresIn");
                long id=n(j,"streamId",1,VoiceWire.U32),gid=n(j,"grantId",1,VoiceWire.U32),
                    owner=n(j,"ownerId",1,VoiceWire.MAX_ID),remaining=n(j,"expiresIn",1,60);
                if(n(j,"controllerId",1,VoiceWire.MAX_ID)!=self)throw new JSONException("desktop arm");
                if(id!=watched||!desktop.arm(id,gid,owner,remaining,now())){
                    send(Api.object("type","desktop.revoke","streamId",id,"grantId",gid));return;
                }
                note="Удалённое управление включено владельцем.";events.changed();
            }else if(version==3&&type.equals("desktop.denied")){
                shape(j,"type","streamId","requestId","reason");if(!reason(j,true))throw new JSONException("desktop reason");
                long id=n(j,"streamId",1,VoiceWire.U32),rid=n(j,"requestId",1,VoiceWire.U32);
                if(desktop.denied(id,rid)){note="Запрос управления отклонён или истёк.";events.changed();}
            }else if(version==3&&type.equals("desktop.revoked")){
                shape(j,"type","streamId","grantId","reason");if(!reason(j,false))throw new JSONException("desktop reason");
                long id=n(j,"streamId",1,VoiceWire.U32),gid=n(j,"grantId",1,VoiceWire.U32);
                if(desktop.stream==id&&desktop.grant==gid){desktop.clear();note="Удалённое управление прекращено.";events.changed();}
            }else if(type.equals("control.pending")){note="Запрос указателя отправлен.";events.changed();}
            else if(type.equals("control.granted")){
                long owner=n(j,"ownerId",1,VoiceWire.MAX_ID),controller=n(j,"controllerId",1,VoiceWire.MAX_ID);
                long id=n(j,"streamId",1,VoiceWire.U32),g=n(j,"grantId",1,VoiceWire.U32),ttl=n(j,"expiresIn",1,120);
                Stream current=find(id);
                if(current==null||current.owner!=owner||controller!=self||!current.control)throw new JSONException("grant");
                if(id!=watched||!grantRequested||desktop.busy()){
                    send(Api.object("type","control.revoke","streamId",id,"grantId",g));return;
                }
                grant=g;grantStream=id;grantUntil=now()+ttl*1000L;pointerSeq=0;lastPointer=0;grantRequested=false;
                note="Указатель разрешён. Это только визуальная подсказка.";events.changed();
            }else if(type.equals("control.denied")){grantRequested=false;clearGrant();note="Запрос указателя отклонён.";events.changed();}
            else if(type.equals("control.revoked")){
                if(n(j,"grantId",1,VoiceWire.U32)==grant)clearGrant();
                grantRequested=false;note="Разрешение на указатель отозвано.";events.changed();
            }else throw new JSONException("type");
            lastRx=now();
        }catch(Exception invalid){close("protocol");}
    }
    @Override public synchronized void onMessage(WebSocket ws,ByteString bytes){
        if(closed)return;
        try{
            if(!ready||bytes.size()<29||bytes.size()>17+(version>=2?VisualProfile.SCREEN.bytes:VisualImage.MAX_BYTES))throw new IllegalArgumentException();
            ByteBuffer b=ByteBuffer.wrap(bytes.toByteArray());if(b.get()!=2)throw new IllegalArgumentException();
            long owner=b.getLong(),id=Integer.toUnsignedLong(b.getInt()),seq=Integer.toUnsignedLong(b.getInt());
            Stream s=find(id);if(id!=watched||s==null||s.owner!=owner||seq<=rxSeq)return;
            byte[] jpeg=new byte[b.remaining()];b.get(jpeg);VisualImage.validate(jpeg,s.w,s.h,s.profile);
            rxSeq=seq;lastViewerFrame=now();latest=new VisualImage.Frame(owner,id,seq,jpeg);
        }catch(IllegalArgumentException invalid){close("protocol");}
    }
    synchronized VisualImage.Frame takeFrame(){VisualImage.Frame f=latest;latest=null;return f;}
    int version(){return version;}
    synchronized long sent(){return sent;}
    synchronized long dropped(){return dropped;}
    synchronized void droppedFrame(long id){if(own!=null&&own.id==id)dropped++;}
    synchronized boolean ready(){return ready&&!closed;}
    synchronized List<Stream> streams(){return streams;}
    synchronized String name(long id){String s=names.get(id);return s==null?"Участник":s;}
    synchronized String note(){return note;}
    synchronized Stream own(){return own;}
    synchronized long watched(){return watched;}
    synchronized boolean pending(){return pendingStart!=null;}
    synchronized boolean pointerBusy(){return grant!=0||grantRequested;}
    synchronized boolean pointerAllowed(){return grant!=0&&grantStream==watched&&now()<grantUntil;}
    private Stream find(long id){for(Stream s:streams)if(s.id==id)return s;return null;}
    synchronized Stream watchedStream(){return find(watched);}
    private boolean send(JSONObject j){if(closed||socket==null)return false;if(!socket.send(j.toString())){close("unavailable");return false;}return true;}
    synchronized void start(String kind,int w,int h,int fps,Start cb){start(kind,w,h,fps,VisualProfile.LEGACY,cb);}
    synchronized void start(String kind,int w,int h,int fps,VisualProfile profile,Start cb){
        if(!ready()||own!=null||pendingStart!=null||stopping!=0||desktop.busy()||profile==null||
            !profile.allows(kind,w,h,fps)||version==1&&profile!=VisualProfile.LEGACY){cb.failed("unavailable");return;}
        pendingStart=new Stream(0,self,kind,w,h,fps,false,0,profile);startCallback=cb;deadline=now()+8000;note="";
        JSONObject request=Api.object("type","start","kind",kind,"width",w,"height",h,"fps",fps,"controlCapable",false);
        if(version>=2)try{request.put("profile",profile.wire);if(version==3)request.put("desktopCapable",false);}catch(JSONException impossible){throw new IllegalStateException(impossible);}
        send(request);
    }
    synchronized boolean frame(long id,byte[] jpeg){
        if(!ready()||own==null||own.id!=id)return false;
        long n=now();if(n<nextTx||txSeq>VoiceWire.U32||socket.queueSize()>own.profile.bytes){dropped++;return false;}
        try{VisualImage.validate(jpeg,own.w,own.h,own.profile);}catch(IllegalArgumentException e){dropped++;return false;}
        budget=Math.min(own.profile.bytes+9,budget+Math.max(0,n-lastBudget)*own.profile.bytesPerSecond/1000.0);lastBudget=n;
        if(jpeg.length+9>budget){dropped++;return false;}
        budget-=jpeg.length+9;nextTx=n+(1000+own.fps-1)/own.fps;
        ByteBuffer b=ByteBuffer.allocate(jpeg.length+9).put((byte)1).putInt((int)id).putInt((int)txSeq++).put(jpeg);
        if(!socket.send(ByteString.of(b.array()))){close("unavailable");return false;}sent++;return true;
    }
    synchronized void stop(){
        if(pendingStart!=null){close("left");return;}
        if(own!=null){long id=own.id;own=null;stopping=id;deadline=now()+8000;send(Api.object("type","stop","streamId",id));events.changed();}
    }
    synchronized void watch(long id){
        if(!ready())return;
        if(desktop.busy())revokeDesktopLocal();
        if(grant!=0||grantRequested)revoke();
        if(watched!=0)send(Api.object("type","watch","streamId",watched,"enabled",false));
        if(watchPending!=0&&watchPending!=watched)send(Api.object("type","watch","streamId",watchPending,"enabled",false));
        watched=watchPending=0;latest=null;rxSeq=-1;lastViewerFrame=0;
        if(id!=0&&find(id)!=null&&find(id).owner!=self){watchPending=id;deadline=now()+8000;send(Api.object("type","watch","streamId",id,"enabled",true));}
        events.changed();
    }
    synchronized void requestPointer(){
        Stream s=find(watched);
        if(s==null||!s.control||!s.kind.equals("screen")||grant!=0||grantRequested||desktop.busy()||s.desktopController!=0)return;
        grantRequested=true;requestUntil=now()+16000;send(Api.object("type","control.request","streamId",s.id));events.changed();
    }
    synchronized void pointer(int x,int y){
        long n=now();if(!pointerAllowed()||x<0||x>65535||y<0||y>65535||n-lastPointer<60||pointerSeq>VoiceWire.U32)return;
        lastPointer=n;send(Api.object("type","input","streamId",grantStream,"grantId",grant,"seq",pointerSeq++,"x",x,"y",y));
    }
    synchronized boolean desktopRequestAvailable(){
        Stream s=find(watched);
        return version==3&&ready()&&s!=null&&s.desktopCapable&&s.desktopController==0&&s.controller==0&&
                !desktop.busy()&&grant==0&&!grantRequested&&own==null&&pendingStart==null&&stopping==0;
    }
    synchronized boolean desktopBusy(){return desktop.busy();}
    synchronized boolean desktopSourceActive(){return own!=null||pendingStart!=null||stopping!=0;}
    synchronized boolean desktopAwaitingArm(){return desktop.grant!=0&&!desktop.armed;}
    synchronized boolean desktopPending(){return desktop.pendingStream!=0;}
    synchronized long desktopGrant(){return desktop.grant;}
    synchronized int desktopRemaining(){return desktop.remaining(now());}
    synchronized String desktopHost(){return name(desktop.grant!=0?desktop.owner:desktop.pendingOwner);}
    synchronized boolean desktopArmed(){return desktop.permitted(now());}
    synchronized boolean desktopAllowed(){
        Stream s=find(watched);long now=now();
        return ready()&&desktop.permitted(now)&&desktop.stream==watched&&s!=null&&s.desktopCapable&&
                s.desktopController==self&&s.desktopArmed&&s.controller==0&&lastViewerFrame>0&&now-lastViewerFrame<=DesktopControl.FRAME_MS;
    }
    synchronized void requestDesktop(){
        if(!desktopRequestAvailable())return;
        Stream s=find(watched);desktop.begin(s.id,s.owner,now());
        if(send(Api.object("type","desktop.request","streamId",s.id)))events.changed();
    }
    private void revokeDesktopLocal(){
        long id=desktop.stream,gid=desktop.grant;boolean busy=desktop.busy();desktop.clear();
        // If anything is still queued, cancel rather than queue a revoke
        // or unwatch behind an old action/request.
        if(busy&&socket!=null&&socket.queueSize()>0){close("control_slow");return;}
        if(gid!=0)send(Api.object("type","desktop.revoke","streamId",id,"grantId",gid));
    }
    synchronized void stopDesktop(){
        boolean pending=desktop.pendingStream!=0;
        revokeDesktopLocal();
        if(pending)watch(0); // unwatch cancels a still-pending host request
        else events.changed();
    }
    private boolean desktopInput(JSONObject event){
        if(event==null||!desktopAllowed()||desktop.sequence>VoiceWire.U32)return false;
        long n=now();
        // No stale control backlog; disconnect on a congested socket so an
        // old click can never be delivered much later.
        long queued=socket.queueSize();String type=event.optString("type");
        if(queued>0){
            if("move".equals(type)&&queued<=1024)return false;
            close("control_slow");return false;
        }
        if(!desktop.rate(type,n))return false;
        return send(Api.object("type","desktop.input","streamId",desktop.stream,"grantId",desktop.grant,
                "seq",desktop.sequence++,"event",event));
    }
    synchronized boolean desktopMove(int x,int y){return desktopInput(DesktopControl.move(x,y));}
    synchronized boolean desktopClick(int x,int y,String button){return desktopInput(DesktopControl.click(x,y,button));}
    synchronized boolean desktopScroll(int x,int y,int delta){return desktopInput(DesktopControl.scroll(x,y,delta));}
    synchronized boolean desktopText(String value){return desktopInput(DesktopControl.text(value));}
    synchronized boolean desktopKey(String key){return desktopInput(DesktopControl.keyboard(key));}
    private void clearGrant(){grant=grantStream=grantUntil=0;pointerSeq=0;}
    synchronized void revoke(){
        if(grant!=0)send(Api.object("type","control.revoke","streamId",grantStream,"grantId",grant));
        clearGrant();grantRequested=false;events.changed();
    }
    @Override public synchronized void onClosing(WebSocket ws,int code,String reason){close(code==1008&&"session".equals(reason)?"session":"closed");}
    @Override public synchronized void onClosed(WebSocket ws,int code,String reason){close("closed");}
    @Override public synchronized void onFailure(WebSocket ws,Throwable error,Response response){close("unavailable");}
    synchronized void close(String reason){
        if(closed)return;closed=true;ready=false;clearGrant();desktop.clear();latest=null;lastViewerFrame=0;
        if(socket!=null){socket.cancel();socket=null;}
        Start cb=startCallback;startCallback=null;pendingStart=own=null;clock.shutdownNow();
        if(cb!=null)cb.failed(reason);events.ended(reason);
    }
}
