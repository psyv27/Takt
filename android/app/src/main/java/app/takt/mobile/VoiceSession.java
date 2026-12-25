package app.takt.mobile;

import java.util.Collections;
import java.util.List;
import java.util.concurrent.ScheduledThreadPoolExecutor;
import java.util.concurrent.TimeUnit;
import okhttp3.ConnectionSpec;
import okhttp3.OkHttpClient;
import okhttp3.Request;
import okhttp3.Response;
import okhttp3.TlsVersion;
import okhttp3.WebSocket;
import okhttp3.WebSocketListener;
import okio.ByteString;
import org.json.JSONObject;

/** One foreground voice call. Tickets never enter a URL, cookie store, log, intent or saved state. */
final class VoiceSession extends WebSocketListener {
    interface Devices {
        boolean capture(short[] frame); void stopCapture(); void play(short[] frame); void stopPlayback(); void close();
    }
    interface Events {
        void changed();
        void ended(String code);
    }
    private static final OkHttpClient HTTP=new OkHttpClient.Builder()
            .connectionSpecs(Collections.singletonList(new ConnectionSpec.Builder(ConnectionSpec.RESTRICTED_TLS)
                    .tlsVersions(TlsVersion.TLS_1_3).build()))
            .followRedirects(false).followSslRedirects(false).retryOnConnectionFailure(false)
            .connectTimeout(6,TimeUnit.SECONDS).writeTimeout(5,TimeUnit.SECONDS)
            .minWebSocketMessageToCompress(Long.MAX_VALUE).build();
    private final long group, channel, self;
    private final Events events;
    private final VoiceWire.Mixer mixer;
    private final ScheduledThreadPoolExecutor media=new ScheduledThreadPoolExecutor(1);
    private final Devices audio;
    private final WebSocket.Factory sockets;
    private final short[] in=new short[320], out=new short[320];
    private long selfStream,sequence,lastRx,lastPlay,micSince;
    private int generation;
    private boolean joined,closed,wanted,ack,pending;
    private String warning="";
    private WebSocket socket;
    private List<VoiceWire.Peer> roster=Collections.emptyList();

    VoiceSession(long group,long channel,long self,Events e) {
        this(group,channel,self,e,new VoiceAudio(),HTTP);
    }
    VoiceSession(long group,long channel,long self,Events e,Devices audio,WebSocket.Factory sockets) {
        this.group=group;this.channel=channel;this.self=self;events=e;mixer=new VoiceWire.Mixer(self);
        this.audio=audio;this.sockets=sockets;
        media.setExecuteExistingDelayedTasksAfterShutdownPolicy(false);
        media.setContinueExistingPeriodicTasksAfterShutdownPolicy(false);
    }
    static Request request(String origin,long group,long channel,String ticket) {
        if(group<=0 || group>VoiceWire.MAX_ID || channel<=0 || channel>VoiceWire.MAX_ID ||
                ticket==null || !ticket.matches("[A-Za-z0-9_-]{43}")) throw new IllegalArgumentException();
        String safe=Protocol.origin(origin);
        return new Request.Builder().url("wss"+safe.substring(5)+"/api/communities/"+group+"/channels/"+channel+"/voice")
                .header("Authorization","TaktVoice "+ticket).header("Origin",safe)
                .header("X-Takt","1").header("Sec-WebSocket-Protocol",VoiceWire.SUB).build();
    }
    synchronized void connect(String origin,String ticket) {
        if(closed || socket!=null) return;
        lastRx=TimeUnit.NANOSECONDS.toMillis(System.nanoTime());
        socket=sockets.newWebSocket(request(origin,group,channel,ticket),this);
        media.scheduleAtFixedRate(this::tick,0,40,TimeUnit.MILLISECONDS);
    }
    @Override public synchronized void onOpen(WebSocket ws,Response r) {
        if(closed || !VoiceWire.SUB.equals(r.header("Sec-WebSocket-Protocol")) ||
                r.header("Sec-WebSocket-Extensions")!=null) {end("protocol");ws.cancel();}
    }
    @Override public synchronized void onMessage(WebSocket ws,String text) {
        if(closed) return;
        if(text.length()>4096) {end("protocol");return;}
        try {
            JSONObject j=new JSONObject(text); String type=j.getString("type");
            if(type.equals("ping") && joined) {
                long n=VoiceWire.number(j,"n",0,VoiceWire.U32);
                if(!ws.send("{\"type\":\"pong\",\"n\":"+n+"}")) throw new IllegalStateException();
            } else if(type.equals("ready") && !joined) {
                if(VoiceWire.number(j,"version",1,1)!=1 || !j.getString("codec").equals("pcmu8k40") ||
                        VoiceWire.number(j,"communityId",1,VoiceWire.MAX_ID)!=group ||
                        VoiceWire.number(j,"channelId",1,VoiceWire.MAX_ID)!=channel ||
                        VoiceWire.number(j,"selfId",1,VoiceWire.MAX_ID)!=self) throw new IllegalArgumentException();
                selfStream=VoiceWire.number(j,"selfStreamId",1,VoiceWire.U32);
                roster=VoiceWire.roster(j,self,selfStream);
                for(VoiceWire.Peer p:roster) if(p.id==self && p.mic) throw new IllegalArgumentException();
                mixer.update(roster);joined=true;events.changed();
            } else if(type.equals("roster") && joined) {
                roster=VoiceWire.roster(j,self,selfStream); mixer.update(roster);
                for(VoiceWire.Peer p:roster) if(p.id==self) {
                    ack=p.mic;
                    if(ack==wanted) pending=false;
                }
                events.changed();
            } else throw new IllegalArgumentException();
            lastRx=TimeUnit.NANOSECONDS.toMillis(System.nanoTime());
        } catch(Exception problem){end("protocol");}
    }
    @Override public synchronized void onMessage(WebSocket ws,ByteString data) {
        if(closed)return;
        if(!joined || data.size()!=337){end("protocol");return;}
        try{mixer.offer(data.toByteArray(),TimeUnit.NANOSECONDS.toMillis(System.nanoTime()));}
        catch(IllegalArgumentException e){end("protocol");}
    }
    @Override public synchronized void onClosing(WebSocket ws,int code,String reason) {
        end(code==1008 && "session".equals(reason) ? "session" : "closed");
    }
    @Override public synchronized void onClosed(WebSocket ws,int code,String r){end("closed");}
    @Override public synchronized void onFailure(WebSocket ws,Throwable t,Response r) {
        end("unavailable"); // A rejected single-use ticket is not proof the Accounts session expired.
    }
    synchronized boolean joined(){return joined&&!closed;}
    synchronized boolean wanted(){return wanted;}
    synchronized boolean pending(){return pending;}
    synchronized boolean sending(){return joined&&!closed&&wanted&&ack;}
    synchronized List<VoiceWire.Peer> peers(){return roster;}
    synchronized String warning(){return warning;}
    synchronized void mic(boolean enabled){
        if(closed || !joined || enabled==wanted || (enabled && pending))return;
        wanted=enabled;pending=true;micSince=TimeUnit.NANOSECONDS.toMillis(System.nanoTime());generation++;warning="";
        if(!enabled)media.execute(audio::stopCapture);
        if(!socket.send("{\"type\":\"mic\",\"enabled\":"+enabled+"}")){end("unavailable");return;}
        events.changed();
    }
    // Serialize non-blocking device I/O with mic/leave transitions: no tick can start
    // recording or playback after leave() has invalidated this session.
    private synchronized void tick() {
        long now=TimeUnit.NANOSECONDS.toMillis(System.nanoTime()); boolean tx,rx; int gen;
        synchronized(this){
            if(closed)return;
            if(now-lastRx>(joined?45000:10000) || (pending && now-micSince>7000)){end("timeout");return;}
            gen=generation;tx=wanted&&ack;rx=joined&&mixer.mix(out,now);
        }
        try{
            if(rx){audio.play(out);lastPlay=now;}
            else if(now-lastPlay>200){audio.stopPlayback();}
        }catch(RuntimeException e){end("playback");return;}
        if(!tx){audio.stopCapture();return;}
        try{
            if(!audio.capture(in))return;
            synchronized(this) {
                if(closed || gen!=generation || !wanted || !ack) return;
                if(sequence>VoiceWire.U32){end("limit");return;}
                // At most two queued frames. Sequence gaps signal dropped audio, not delayed replay.
                long seq=sequence++;
                if(socket.queueSize()>325) return;
                if(!socket.send(ByteString.of(VoiceWire.tx(seq,in))))end("unavailable");
            }
        }catch(RuntimeException e){
            audio.stopCapture();
            synchronized(this){if(!closed && generation==gen){mic(false);warning="Микрофон недоступен. Можно слушать.";events.changed();}}
        }
    }
    private synchronized void end(String why) {
        if(closed) return;
        closed=true;joined=false;wanted=ack=false;generation++;
        if(socket!=null){socket.cancel();socket=null;}
        roster=Collections.emptyList();mixer.clear();
        media.execute(()->{audio.close();java.util.Arrays.fill(in,(short)0);java.util.Arrays.fill(out,(short)0);});
        media.shutdown();events.ended(why);
    }
    void leave(){end("left");}
}
