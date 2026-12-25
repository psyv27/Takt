package app.takt.mobile;
import java.util.*;
import java.util.concurrent.*;
import java.util.function.BooleanSupplier;
import java.awt.Color;import java.awt.Font;import java.awt.Graphics2D;
import java.awt.image.BufferedImage;
import java.io.*;
import java.security.MessageDigest;
import javax.imageio.*;
import javax.imageio.stream.ImageOutputStream;
import okhttp3.*;
import org.json.*;

/** Actual Java/native TLS WebSocket loopback; taps synthetic 6kHz PCM and generated moving JPEG only. */
public final class AndroidQualitySmoke {
 static void check(boolean ok,String why){if(!ok)throw new AssertionError(why);}
 static void waitFor(String why,BooleanSupplier done)throws Exception {
   long until=System.nanoTime()+TimeUnit.SECONDS.toNanos(8);
   while(!done.getAsBoolean()&&System.nanoTime()<until)Thread.sleep(16);
   check(done.getAsBoolean(),why);
 }
 static JSONObject action(Api a,Object... p)throws Exception{return a.call("action",Api.object(p));}
 static class Device implements VoiceSession.Devices {
   final int rate,hz;volatile int captures,frames;volatile double rmsMax;
   long phase;
   Device(int rate,int hz){this.rate=rate;this.hz=hz;}
   public boolean capture(short[] b){
     check(b.length==rate/25,"capture length");captures++;
     for(int i=0;i<b.length;i++,phase++)b[i]=(short)(6000*Math.sin(2*Math.PI*hz*phase/rate));
     return true;
   }
   public void play(short[] b){
     check(b.length==rate/25,"play length");
     double square=0;for(short v:b)square+=(double)v*v;
     rmsMax=Math.max(rmsMax,Math.sqrt(square/b.length));frames++;
   }
   public void stopCapture(){} public void stopPlayback(){} public void close(){}
   void reset(){frames=0;rmsMax=0;}
 }
 static byte[] frame(int width,int height,int index)throws Exception {
   BufferedImage image=new BufferedImage(width,height,BufferedImage.TYPE_INT_RGB);
   Graphics2D g=image.createGraphics();
   try{
     g.setColor(new Color(29,41,70));g.fillRect(0,0,width,height);
     g.setColor(new Color(222,60,125));g.fillRect(index*19%(width-200),40,190,240);
     g.setColor(new Color(37,195,92));g.fillRect(width-100,100,100,height-200);
     g.setColor(Color.WHITE);g.setFont(new Font("Dialog",Font.BOLD,48));
     g.drawString("Takt fixture "+index,60,height-90);
   }finally{g.dispose();}
   ByteArrayOutputStream bytes=new ByteArrayOutputStream();
   ImageWriter writer=ImageIO.getImageWritersByFormatName("jpeg").next();
   try(ImageOutputStream out=ImageIO.createImageOutputStream(bytes)){
     writer.setOutput(out);
     ImageWriteParam p=writer.getDefaultWriteParam();p.setCompressionMode(ImageWriteParam.MODE_EXPLICIT);p.setCompressionQuality(.72f);
     writer.write(null,new IIOImage(image,null,null),p);
   }finally{writer.dispose();}
   return VisualImage.withoutMetadata(bytes.toByteArray());
 }
 static OkHttpClient client(Class<?> type)throws Exception {
   var f=type.getDeclaredField("HTTP");f.setAccessible(true);return (OkHttpClient)f.get(null);
 }
 public static void main(String[] args)throws Exception{
   System.setProperty("javax.net.ssl.trustStorePassword",Objects.requireNonNull(System.getenv("TAKT_SMOKE_STORE_PASS")));
   String base=args[0];check(base.matches("https://127\\.0\\.0\\.1:[0-9]+"),"loopback only");
   Api[] api=new Api[3];long[] ids=new long[3];int[] ver={2,2,1};
   Device[] devices={new Device(16000,6000),new Device(16000,1000),new Device(8000,1000)};
   VoiceSession[] voices=new VoiceSession[3];MediaSession[] movie=new MediaSession[3];
   List<String> failures=new CopyOnWriteArrayList<>();
   OkHttpClient vh=client(VoiceSession.class),mh=client(MediaSession.class);
   try{
     for(int i=0;i<3;i++){api[i]=new Api(base);ids[i]=api[i].call("register",Api.object("username","quality_"+i,"password",UUID.randomUUID().toString())).getJSONObject("user").getLong("id");}
     long cid=action(api[0],"action","community.create","name","Quality QA").getLong("communityId");
     for(int i=1;i<3;i++)action(api[i],"action","invite.accept","code",action(api[0],"action","invite.create","communityId",cid).getString("code"));
     JSONArray list=api[0].call("communities/"+cid,null).getJSONArray("channels");long channel=0;
     for(int i=0;i<list.length();i++)if("voice".equals(list.getJSONObject(i).getString("kind")))channel=list.getJSONObject(i).getLong("id");
     check(channel>0,"voice channel");String prefix="communities/"+cid+"/channels/"+channel+"/";
     for(int i=0;i<3;i++){
       Api.MediaTicket ticket=ver[i]==2?api[i].mediaTicket(prefix+"voice-ticket"):Api.parseMediaTicket(api[i].call(prefix+"voice-ticket",Api.object()),1);
       check(ticket.version==ver[i],"negotiated voice version");
       voices[i]=new VoiceSession(cid,channel,ids[i],new VoiceSession.Events(){public void changed(){}public void ended(String reason){if(!reason.equals("left"))failures.add(reason);}},devices[i],vh,new VoiceSettings(),ticket.version);
       voices[i].connect(base,ticket.value);final int j=i;waitFor("voice ready "+i,()->voices[j].joined()||!failures.isEmpty());check(failures.isEmpty(),"voice failure");
       Api.MediaTicket visual=ver[i]==2?api[i].mediaTicket(prefix+"media-ticket"):Api.parseMediaTicket(api[i].call(prefix+"media-ticket",Api.object()),1);
       check(visual.version==ver[i],"negotiated media version");
       movie[i]=new MediaSession(cid,channel,ids[i],new MediaSession.Events(){public void changed(){}public void ended(String reason){if(!reason.equals("left"))failures.add(reason);}},mh,visual.version);
       movie[i].connect(base,visual.value);waitFor("media ready "+i,()->movie[j].ready()||!failures.isEmpty());check(failures.isEmpty(),"media failure");
     }
     waitFor("mixed roster",()->Arrays.stream(voices).allMatch(v->v.peers().size()==3));
     for(Device d:devices)check(d.captures==0,"capture on join");
     voices[0].mic(true);waitFor("wide to both peers",()->devices[1].frames>10&&devices[2].frames>10);
     double wide=devices[1].rmsMax,narrow=devices[2].rmsMax;
     check(wide>4000&&narrow<wide*.40,"6kHz highband/lowpass: "+wide+" vs "+narrow);
     check(devices[0].frames==0,"self echo");voices[0].mic(false);waitFor("mute HD",()->!voices[0].pending());Thread.sleep(190);
     devices[0].reset();voices[2].mic(true);waitFor("legacy to wide",()->devices[0].frames>10);
     double legacy=devices[0].rmsMax;check(legacy>3200,"legacy 1kHz signal missing");
     voices[2].mic(false);waitFor("mute legacy",()->!voices[2].pending());int captures=devices[2].captures;Thread.sleep(180);check(captures==devices[2].captures,"capture after mute");
     System.out.printf(Locale.ROOT,"PCM actual WebSocket: 6kHz HD receiver RMS %.2f, legacy lowpass RMS %.2f; legacy 1kHz→HD RMS %.2f%n",wide,narrow,legacy);
     final long[] stream={0};
     movie[0].start("screen",1280,720,6,VisualProfile.SCREEN,new MediaSession.Start(){
       public void ready(MediaSession.Stream s){stream[0]=s.id;}public void failed(String reason){failures.add(reason);}
     });
     waitFor("enhanced screen started",()->movie[0].own()!=null);long sid=movie[0].own().id;
     waitFor("v2 screen roster",()->movie[1].streams().stream().anyMatch(s->s.id==sid));
     check(movie[2].streams().stream().noneMatch(s->s.id==sid),"v1 sees enhanced stream");
     movie[1].watch(sid);waitFor("watch ack",()->movie[1].watched()==sid);
     Set<String> distinct=new HashSet<>();long begin=System.nanoTime();int tx=0,index=0,max=0;
     while(System.nanoTime()-begin<TimeUnit.SECONDS.toNanos(6)){
       byte[] data=frame(1280,720,index++);VisualImage.validate(data,1280,720,VisualProfile.SCREEN);max=Math.max(max,data.length);
       if(movie[0].frame(sid,data))tx++;
       Thread.sleep(185);
       VisualImage.Frame actual=movie[1].takeFrame();
       if(actual!=null){BufferedImage decoded=ImageIO.read(new ByteArrayInputStream(actual.jpeg));check(decoded!=null&&decoded.getWidth()==1280&&decoded.getHeight()==720,"decoded screen dimensions");
         distinct.add(Base64.getEncoder().encodeToString(MessageDigest.getInstance("SHA-256").digest(actual.jpeg)));}
     }
     check(tx>=15&&distinct.size()>=15&&max<=98304,"moving screen "+tx+"/"+distinct.size());
     System.out.println("Moving 1280x720 screen over 6s: sent="+tx+", unique decoded received="+distinct.size()+", max JPEG="+max);
     movie[0].stop();waitFor("enhanced stop",()->movie[1].streams().stream().noneMatch(s->s.id==sid));
     movie[0].start("camera",640,360,3,VisualProfile.LEGACY,new MediaSession.Start(){
       public void ready(MediaSession.Stream s){}public void failed(String reason){failures.add(reason);}
     });
     waitFor("legacy camera start",()->movie[0].own()!=null);long compat=movie[0].own().id;
     waitFor("legacy visibility",()->movie[2].streams().stream().anyMatch(s->s.id==compat));
     movie[2].watch(compat);waitFor("legacy watch",()->movie[2].watched()==compat);
     check(movie[0].frame(compat,frame(640,360,1)),"legacy send");
     final boolean[] seen={false};waitFor("legacy receive",()->{if(seen[0])return true;VisualImage.Frame f=movie[2].takeFrame();if(f!=null){seen[0]=true;return true;}return false;});
     check(seen[0]&&failures.isEmpty(),"legacy profile delivery");
     System.out.println("PASS v2/v1 native tickets, explicit muted joins, HD waveform, legacy frequency conversion, changing 720p screen, v1 enhanced isolation, legacy viewing, stop");
   }finally{
     for(VoiceSession s:voices)if(s!=null)s.leave();
     for(MediaSession s:movie)if(s!=null)s.close("left");
     for(OkHttpClient c:new OkHttpClient[]{vh,mh}){c.dispatcher().executorService().shutdown();c.connectionPool().evictAll();}
   }
 }
}
