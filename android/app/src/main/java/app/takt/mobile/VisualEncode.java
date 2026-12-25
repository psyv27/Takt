package app.takt.mobile;

import android.graphics.Bitmap;
import android.graphics.Canvas;
import android.graphics.Color;
import android.graphics.Matrix;
import android.graphics.Paint;
import android.graphics.RectF;
import java.io.ByteArrayOutputStream;

/** Bounded reusable-sized JPEG frames, never files. All work runs on the capture worker. */
final class VisualEncode {
    static byte[] jpeg(Bitmap image,int width,int height,int preferredQuality){
        if(!VisualImage.dimensions(width,height)||image==null)return null;
        Bitmap scaled=image;
        if(image.getWidth()!=width||image.getHeight()!=height){
            scaled=Bitmap.createBitmap(width,height,Bitmap.Config.ARGB_8888);
            Canvas c=new Canvas(scaled);c.drawColor(Color.BLACK);
            float f=Math.min((float)width/image.getWidth(),(float)height/image.getHeight());
            float w=image.getWidth()*f,h=image.getHeight()*f;
            c.drawBitmap(image,null,new RectF((width-w)/2,(height-h)/2,(width+w)/2,(height+h)/2),new Paint(Paint.FILTER_BITMAP_FLAG));
        }
        try{
            for(int q:new int[]{preferredQuality,Math.min(preferredQuality,43),28,18}){
                ByteArrayOutputStream out=new ByteArrayOutputStream(16*1024);
                if(scaled.compress(Bitmap.CompressFormat.JPEG,q,out)&&out.size()<=VisualImage.MAX_BYTES){
                    byte[] data=VisualImage.withoutMetadata(out.toByteArray());
                    try{VisualImage.validate(data,width,height);return data;}catch(IllegalArgumentException invalid){return null;}
                }
            }
            return null;
        }finally{if(scaled!=image)scaled.recycle();}
    }
    private VisualEncode(){}
}
