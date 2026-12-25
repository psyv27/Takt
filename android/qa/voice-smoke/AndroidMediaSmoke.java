package app.takt.mobile;
import java.util.*;
import java.util.concurrent.*;
import java.util.concurrent.atomic.*;
import java.util.function.BooleanSupplier;
import java.nio.ByteBuffer;
import okhttp3.*;
import okio.ByteString;
import org.json.*;

/** Actual strict TLS + Node, but visual frames and consent responses are synthetic test-only fixtures. */
public final class AndroidMediaSmoke {
 static final byte[] FRAME=Base64.getDecoder().decode("/9j/4AAQSkZJRgABAQAAAQABAAD/2wBDAA8LDA0MCg8NDA0REA8SFyYZFxUVFy8iJBwmODE7OjcxNjU9RVhLPUFUQjU2TWlOVFteY2RjPEpsdGxgc1hhY1//2wBDARARERcUFy0ZGS1fPzY/X19fX19fX19fX19fX19fX19fX19fX19fX19fX19fX19fX19fX19fX19fX19fX19fX1//wAARCAAYACADASIAAhEBAxEB/8QAHwAAAQUBAQEBAQEAAAAAAAAAAAECAwQFBgcICQoL/8QAtRAAAgEDAwIEAwUFBAQAAAF9AQIDAAQRBRIhMUEGE1FhByJxFDKBkaEII0KxwRVS0fAkM2JyggkKFhcYGRolJicoKSo0NTY3ODk6Q0RFRkdISUpTVFVWV1hZWmNkZWZnaGlqc3R1dnd4eXqDhIWGh4iJipKTlJWWl5iZmqKjpKWmp6ipqrKztLW2t7i5usLDxMXGx8jJytLT1NXW19jZ2uHi4+Tl5ufo6erx8vP09fb3+Pn6/8QAHwEAAwEBAQEBAQEBAQAAAAAAAAECAwQFBgcICQoL/8QAtREAAgECBAQDBAcFBAQAAQJ3AAECAxEEBSExBhJBUQdhcRMiMoEIFEKRobHBCSMzUvAVYnLRChYkNOEl8RcYGRomJygpKjU2Nzg5OkNERUZHSElKU1RVVldYWVpjZGVmZ2hpanN0dXZ3eHl6goOEhYaHiImKkpOUlZaXmJmaoqOkpaanqKmqsrO0tba3uLm6wsPExcbHyMnK0tPU1dbX2Nna4uPk5ebn6Onq8vP09fb3+Pn6/9oADAMBAAIRAxEAPwClRRRWB4Jl0UUV7h6JqUUUV4Z5xl0UUV7h6J//2Q==");
 static void check(boolean ok,String msg){if(!ok)throw new AssertionError(msg);}
 static void waitFor(String msg,BooleanSupplier test)throws Exception{
    long end=System.nanoTime()+TimeUnit.SECONDS.toNanos(6);
    while(!test.getAsBoolean()&&System.nanoTime()<end)Thread.sleep(10);check(test.getAsBoolean(),msg);
 }
 static JSONObject action(Api a,Object... pairs)throws Exception{return a.call("action",Api.object(pairs));}
 static class Desktop extends WebSocketListener{
    volatile WebSocket ws;final List<JSONObject> events=new CopyOnWriteArrayList<>();
    public void onMessage(WebSocket socket,String text){
        JSONObject j=new JSONObject(text);events.add(j);
        if("ping".equals(j.optString("type")))socket.send(Api.object("type","pong","n",j.optLong("n")).toString());
    }
    JSONObject event(String type){for(JSONObject j:events)if(type.equals(j.optString("type")))return j;return null;}
    void send(Object... pairs){check(ws.send(Api.object(pairs).toString()),"fixture send");}
    void frame(long id,long seq){ws.send(ByteString.of(ByteBuffer.allocate(9+FRAME.length).put((byte)1).putInt((int)id).putInt((int)seq).put(FRAME).array()));}
 }
 static String ticket(Api api,long cid,long chid)throws Exception{return api.call("communities/"+cid+"/channels/"+chid+"/media-ticket",Api.object()).getString("ticket");}
 public static void main(String[] args)throws Exception{
    System.setProperty("javax.net.ssl.trustStorePassword",Objects.requireNonNull(System.getenv("TAKT_SMOKE_STORE_PASS")));
    String origin=args[0];check(origin.matches("https://127\\.0\\.0\\.1:[0-9]+"),"loopback only");
    var field=MediaSession.class.getDeclaredField("HTTP");field.setAccessible(true);OkHttpClient http=(OkHttpClient)field.get(null);
    Api[] api=new Api[3];long[] ids=new long[3];MediaSession[] clients=new MediaSession[2];
    Desktop c=new Desktop();List<String> ends=new CopyOnWriteArrayList<>();
    try{
      for(int i=0;i<3;i++){
        api[i]=new Api(origin);ids[i]=api[i].call("register",Api.object("username","visual_"+i,"password",UUID.randomUUID().toString())).getJSONObject("user").getLong("id");
      }
      long cid=action(api[0],"action","community.create","name","Visual smoke").getLong("communityId");
      for(int i=1;i<3;i++){
        String code=action(api[0],"action","invite.create","communityId",cid).getString("code");
        action(api[i],"action","invite.accept","code",code);
      }
      long chid=0;JSONArray channels=api[0].call("communities/"+cid,null).getJSONArray("channels");
      for(int i=0;i<channels.length();i++)if(channels.getJSONObject(i).getString("kind").equals("voice"))chid=channels.getJSONObject(i).getLong("id");
      check(chid>0,"voice-kind channel");
      for(int i=0;i<2;i++){
        clients[i]=new MediaSession(cid,chid,ids[i],new MediaSession.Events(){public void changed(){}public void ended(String reason){ends.add(reason);}});
        clients[i].connect(origin,ticket(api[i],cid,chid));
      }
      final MediaSession a=clients[0],b=clients[1];
      waitFor("Android media sessions ready",()->a.ready()&&b.ready());
      c.ws=http.newWebSocket(MediaSession.request(origin,cid,chid,ticket(api[2],cid,chid)),c);
      waitFor("fixture desktop ready",()->c.event("ready")!=null);
      AtomicReference<MediaSession.Stream> started=new AtomicReference<>();
      a.start("camera",32,24,2,new MediaSession.Start(){
        public void ready(MediaSession.Stream stream){started.set(stream);}
        public void failed(String why){throw new AssertionError(why);}
      });
      waitFor("camera start",()->started.get()!=null&&a.streams().size()==1&&b.streams().size()==1);
      long cameraId=started.get().id;check(a.frame(cameraId,FRAME),"initial frame");
      Thread.sleep(550);check(b.takeFrame()==null,"frame reached unsubscribed receiver");
      b.watch(cameraId);waitFor("watch ack",()->b.watched()==cameraId);
      check(a.frame(cameraId,FRAME),"subscribed frame");
      AtomicReference<VisualImage.Frame> received=new AtomicReference<>();
      waitFor("camera frame",()->{VisualImage.Frame f=b.takeFrame();if(f!=null)received.set(f);return received.get()!=null;});
      check(Arrays.equals(FRAME,received.get().jpeg),"camera bytes changed");
      c.send("type","start","kind","screen","width",32,"height",24,"fps",2,"controlCapable",true);
      waitFor("desktop stream",()->c.event("started")!=null&&b.streams().size()==2);
      long screenId=c.event("started").getLong("streamId");b.watch(screenId);waitFor("screen watch ack",()->b.watched()==screenId);
      c.frame(screenId,1);received.set(null);
      waitFor("screen frame",()->{VisualImage.Frame f=b.takeFrame();if(f!=null)received.set(f);return received.get()!=null&&received.get().stream==screenId;});
      b.pointer(1,2);check(c.event("input")==null,"pointer before consent");
      b.requestPointer();waitFor("owner consent request",()->c.event("control.request")!=null);
      long request=c.event("control.request").getLong("requestId");
      c.send("type","control.answer","streamId",screenId,"requestId",request,"allow",true);
      waitFor("pointer granted",b::pointerAllowed);
      b.pointer(32000,12000);waitFor("pointer reached owner",()->c.event("input")!=null);
      JSONObject pointer=c.event("input");check(pointer.getInt("x")==32000&&pointer.getInt("y")==12000&&pointer.getLong("controllerId")==ids[1],"wrong pointer scope");
      long grant=c.event("control.granted").getLong("grantId");
      c.send("type","control.revoke","streamId",screenId,"grantId",grant);
      waitFor("revoke",()->!b.pointerAllowed());
      int delivered=c.events.size();b.pointer(1,2);Thread.sleep(150);List<JSONObject> after=new ArrayList<>(c.events);check(after.subList(Math.min(delivered,after.size()),after.size()).stream().noneMatch(x->"input".equals(x.optString("type"))),"pointer after revoke");
      a.stop();waitFor("camera removed",()->b.streams().size()==1);
      api[2].call("logout",Api.object());waitFor("revoked stream removed",()->b.streams().isEmpty()&&b.watched()==0);
      check(a.ready()&&b.ready()&&ends.isEmpty(),"unrelated Android media connection lost");
      System.out.println("PASS: real Android Java HTTPS media tickets + independent TLS1.3/WSS, synthetic JPEG camera + desktop screen subscription, explicit pointer grant/revoke, logout removal; no hardware capture/input");
    }finally{
      for(MediaSession ms:clients)if(ms!=null)ms.close("left");
      if(c.ws!=null)c.ws.cancel();
      http.dispatcher().executorService().shutdown();http.connectionPool().evictAll();
    }
 }
}
