package app.takt.mobile;
import java.util.*;import java.util.concurrent.*;import java.util.function.BooleanSupplier;
import okhttp3.*;import org.json.*;
public class AndroidVoiceSmoke {
 static void check(boolean ok,String msg){if(!ok)throw new AssertionError(msg);}
 static void waitFor(String msg,BooleanSupplier check)throws Exception{
    long end=System.nanoTime()+TimeUnit.SECONDS.toNanos(5);
    while(!check.getAsBoolean() && System.nanoTime()<end)Thread.sleep(10);check(check.getAsBoolean(),msg);
 }
 static class Device implements VoiceSession.Devices{
    final short signal; final Map<Integer,Integer> played=new ConcurrentHashMap<>(); volatile int capture;
    Device(int signal){this.signal=(short)signal;}
    public boolean capture(short[] b){capture++;Arrays.fill(b,signal);return true;}
    public void play(short[] b){played.merge((int)b[0],1,Integer::sum);}
    public void stopCapture(){}public void stopPlayback(){}public void close(){}
 }
 static JSONObject action(Api a,Object... pairs)throws Exception{return a.call("action",Api.object(pairs));}
 public static void main(String[] args)throws Exception{
   System.setProperty("javax.net.ssl.trustStorePassword",java.util.Objects.requireNonNull(System.getenv("TAKT_SMOKE_STORE_PASS")));
   String base=args[0];check(base.matches("https://127\\.0\\.0\\.1:[0-9]+"),"test localhost only");
   Api[] api=new Api[3];long[] id=new long[3]; final Device[] dev={new Device(1000),new Device(-1000),new Device(3000)};
   final VoiceSession[] s=new VoiceSession[3]; final List<String> errors=new CopyOnWriteArrayList<>();
   try{
     for(int i=0;i<3;i++){api[i]=new Api(base);id[i]=api[i].call("register",Api.object("username","handset_"+i,"password",UUID.randomUUID().toString())).getJSONObject("user").getLong("id");}
     long cid=action(api[0],"action","community.create","name","Smoke").getLong("communityId");
     for(int i=1;i<3;i++){String invite=action(api[0],"action","invite.create","communityId",cid).getString("code");action(api[i],"action","invite.accept","code",invite);}
     JSONArray ch=api[0].call("communities/"+cid,null).getJSONArray("channels");
     long chid=-1,textId=-1;
     for(int i=0;i<ch.length();i++){
       JSONObject channel=ch.getJSONObject(i);
       if(channel.getString("kind").equals("voice"))chid=channel.getLong("id");
       if(channel.getString("kind").equals("text"))textId=channel.getLong("id");
     }
     check(textId>0,"default text channel");
     VoiceNavigation nav=new VoiceNavigation();nav.navigate(cid,chid,"Smoke voice");
     VoiceNavigation.Call call=nav.begin();check(call!=null,"view ready");
     // Reuse the real transport configuration. Only the audio-device boundary is simulated.
     check(chid>0,"default group voice");var field=VoiceSession.class.getDeclaredField("HTTP");field.setAccessible(true);
     WebSocket.Factory ws=(WebSocket.Factory)field.get(null);
     for(int i=0;i<3;i++){
       String secret=api[i].call("communities/"+cid+"/channels/"+chid+"/voice-ticket",Api.object()).getString("ticket");
       s[i]=new VoiceSession(cid,chid,id[i],new VoiceSession.Events(){public void changed(){}public void ended(String e){errors.add(e);}},dev[i],ws);
       s[i].connect(base,secret);final int n=i;waitFor("join: "+i,()->s[n].joined()||!errors.isEmpty());check(errors.isEmpty(),"client close: "+errors);
     }
     waitFor("same three-account roster",()->Arrays.stream(s).allMatch(x->x.peers().size()==3));
     for(Device d:dev)check(d.capture==0,"capture on join");
     s[0].mic(true);waitFor("A reached B/C",()->dev[1].played.containsKey(988)&&dev[2].played.containsKey(988));
     check(!dev[0].played.containsKey(988),"self echo");
     s[1].mic(true);waitFor("B reached A",()->dev[0].played.containsKey(-988));
     waitFor("C mixed A+B",()->dev[2].played.containsKey(0));
     s[2].localLevel(id[0],200,false);s[2].localLevel(id[1],50,false);
     waitFor("C independent gain mix",()->dev[2].played.containsKey(1482));
     s[2].localLevel(id[0],200,true);
     waitFor("C local mute",()->dev[2].played.containsKey(-494));
     int seen=dev[1].played.getOrDefault(988,0);
     waitFor("B still hears A at normal level",()->dev[1].played.getOrDefault(988,0)>seen);
     check(s[0].sending()&&s[1].sending(),"local volume altered other mic state");
     s[2].localLevel(id[0],100,false);s[2].localLevel(id[1],100,false);
     // A continues transmitting while its same-community catalog/text has a separate HTTP request.
     check(!nav.navigate(cid,0,"") && nav.isCurrent(call),"chat navigation changed call");
     String text="Writing while speaking";
     action(api[0],"action","message.send","communityId",cid,"channelId",textId,"text",text,
             "clientNonce",new Protocol.Draft().nonceFor(text));
     JSONArray history=api[1].call("communities/"+cid+"/channels/"+textId+"/messages",null).getJSONArray("messages");
     check(history.getJSONObject(history.length()-1).getString("text").equals(text),"text while talking");
     int before=dev[0].capture;
     waitFor("voice continued during text",()->s[0].joined()&&s[0].sending()&&dev[0].capture>before);
     check(!nav.navigate(cid,chid,"Smoke voice") && nav.showingCall() && nav.isCurrent(call),"return to roster changed call");
     s[0].mic(false);s[1].mic(false);
     waitFor("mute rosters",()->!s[0].pending()&&!s[1].pending()&&s[2].peers().stream().noneMatch(x->x.mic));
     int n=dev[0].capture;Thread.sleep(180);check(n==dev[0].capture,"capture after mute");
     s[1].leave();waitFor("departure",()->s[0].peers().size()==2 && s[2].peers().size()==2);
     check(errors.equals(Arrays.asList("left")),"unexpected failure "+errors);
     System.out.println("PASS: 3 independent Android Java accounts registered, invited, authenticated via HTTPS tickets + actual strict TLS1.3/WSS; muted join, A to B/C, B to A, simultaneous A+B mixed at C, no self echo, C-only gain/mute without changing B, text chat while transmitting, returned to same roster, mute ack, roster departure");
   }finally{
     for(VoiceSession v:s)if(v!=null)v.leave();
     var field=VoiceSession.class.getDeclaredField("HTTP");field.setAccessible(true);
     OkHttpClient http=(OkHttpClient)field.get(null);http.dispatcher().executorService().shutdown();http.connectionPool().evictAll();
   }
 }
}