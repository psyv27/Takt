package app.takt.mobile;

import android.graphics.Bitmap;
import android.graphics.Canvas;
import android.graphics.Color;
import android.graphics.Paint;
import android.graphics.RectF;
import java.io.ByteArrayOutputStream;

/** One bounded JPEG encode at a time, adaptive quality on the capture worker. */
final class VisualEncode {
    static final class Adaptive {
        final VisualProfile profile;final int fps;
        private int quality;
        Adaptive(VisualProfile profile,int fps,boolean screen){
            this.profile=profile;this.fps=fps;quality=screen?72:62;
        }
        byte[] jpeg(Bitmap image,int w,int h){
            byte[] result=VisualEncode.jpeg(image,w,h,quality,profile);
            if(result==null)quality=Math.max(18,quality-8);
            return result;
        }
        void feedback(byte[] data,boolean sent){
            if(data==null)return;
            int target=profile.bytesPerSecond/Math.max(1,fps);
            if(!sent||data.length>target*1.2)quality=Math.max(18,quality-4);
            else if(data.length<target*.65)quality=Math.min(80,quality+2);
        }
    }
    static byte[] jpeg(Bitmap image,int width,int height,int preferredQuality){
        return jpeg(image,width,height,preferredQuality,VisualProfile.LEGACY);
    }
    static byte[] jpeg(Bitmap image,int width,int height,int preferredQuality,VisualProfile profile){
        if(!profile.dimensions(width,height)||image==null)return null;
        Bitmap scaled=image;
        if(image.getWidth()!=width||image.getHeight()!=height){
            scaled=Bitmap.createBitmap(width,height,Bitmap.Config.ARGB_8888);
            Canvas c=new Canvas(scaled);c.drawColor(Color.BLACK);
            float f=Math.min((float)width/image.getWidth(),(float)height/image.getHeight());
            float w=image.getWidth()*f,h=image.getHeight()*f;
            c.drawBitmap(image,null,new RectF((width-w)/2,(height-h)/2,(width+w)/2,(height+h)/2),new Paint(Paint.FILTER_BITMAP_FLAG));
        }
        try{
            int q=Math.max(18,Math.min(85,preferredQuality));
            int[] attempts={q,Math.max(18,q-18),18};int prior=-1;
            for(int value:attempts){
                if(value==prior)continue;prior=value;
                ByteArrayOutputStream out=new ByteArrayOutputStream(16*1024);
                if(scaled.compress(Bitmap.CompressFormat.JPEG,value,out)&&out.size()<=profile.bytes+4096){
                    byte[] data=VisualImage.withoutMetadata(out.toByteArray());
                    try{VisualImage.validate(data,width,height,profile);return data;}catch(IllegalArgumentException invalid){/* Try lower quality. */}
                }
            }
            return null;
        }finally{if(scaled!=image)scaled.recycle();}
    }
    private VisualEncode(){}
}
